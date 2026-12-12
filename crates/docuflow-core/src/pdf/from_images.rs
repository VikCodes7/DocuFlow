//! Images to PDF (doc §4.3, §8): one page per image, each page sized to its
//! image, in the order given.
//!
//! How each image is stored:
//!
//! | Input | Stored as | Re-encoded? |
//! |---|---|---|
//! | JPEG (8-bit baseline/progressive) | `DCTDecode`, the original data | No: metadata segments removed only |
//! | PNG, lossless WebP | `FlateDecode` (PNG "Up" predictor) | No: lossless |
//! | Lossy WebP, unusual JPEG | `DCTDecode` at quality 92 | Yes (no PDF equivalent) |
//! | Transparency | extra `FlateDecode` soft mask (`SMask`) | No |
//!
//! A JPEG's EXIF orientation can't be applied without re-encoding, so the
//! page draws the stored image through a transformation matrix that rotates
//! or mirrors it upright (§ [`placement`]). Decoded images are upright
//! already.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::metadata::Orientation;
use image::{ImageDecoder, ImageFormat, ImageReader};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use super::jpeg::{self, JpegHeader};
use crate::error::{CoreError, CoreResult};
use crate::images::{self, Layout, OutputFormat, Prepared};
use crate::job::{JobContext, Stage};
use crate::limits::Limits;

/// Assumed when an image doesn't say (most screenshots and phone photos).
pub const DEFAULT_DPI: f64 = 96.0;
/// Quality for images that must be re-encoded as JPEG (lossy WebP and rare
/// JPEG variants). High, because they were lossy already.
pub const REENCODE_QUALITY: u8 = 92;
/// Largest page side most PDF readers accept (200 inches, PDF 1.6 limit).
pub const MAX_PAGE_POINTS: f64 = 14_400.0;
/// Smallest page side PDF readers accept.
pub const MIN_PAGE_POINTS: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfSummary {
    pub pages: u32,
    /// Images stored with their original JPEG data.
    pub jpegs_kept: u32,
}

/// Builds a PDF from `inputs` and writes it to `out`.
///
/// Inputs are checked against `limits` one by one; the total size of the
/// embedded image data may not exceed `limits.max_pdf_bytes`.
pub fn images_to_pdf<W: Write>(
    inputs: &[PathBuf],
    out: &mut W,
    limits: &Limits,
    ctx: &JobContext,
) -> CoreResult<PdfSummary> {
    if inputs.is_empty() {
        return Err(CoreError::invalid_input("no images"));
    }
    let count = u32::try_from(inputs.len()).unwrap_or(u32::MAX);
    limits.check_pdf_pages(count)?;

    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::with_capacity(inputs.len());
    let mut total_bytes = 0u64;
    let mut jpegs_kept = 0;

    for (i, path) in inputs.iter().enumerate() {
        ctx.check_cancelled()?;
        ctx.report(
            Stage::Processing,
            5.0 + 85.0 * i as f32 / inputs.len() as f32,
        );

        let image = embeddable_image(path, limits)?;
        total_bytes += image.stored_bytes();
        if total_bytes > limits.max_pdf_bytes {
            return Err(CoreError::FileTooLarge {
                limit_bytes: limits.max_pdf_bytes,
                actual_bytes: total_bytes,
            });
        }
        jpegs_kept += u32::from(image.original_jpeg);
        kids.push(Object::Reference(add_page(&mut doc, pages_id, image)));
    }

    ctx.check_cancelled()?;
    ctx.report(Stage::Writing, 90.0);
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => count,
            "Kids" => kids,
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    // No title, author or dates: they'd reveal file names or when it was made.
    let info = doc.add_object(dictionary! { "Producer" => Object::string_literal("DocuFlow") });
    doc.trailer.set("Info", info);
    // `save_to` returns `std::io::Result`; io errors keep only their kind.
    doc.save_to(out)?;

    Ok(PdfSummary {
        pages: count,
        jpegs_kept,
    })
}

/// An image ready to place on a page.
struct PageImage {
    /// The image XObject (without `SMask`; added when placed).
    image: Stream,
    /// Soft mask for transparency.
    smask: Option<Stream>,
    /// ICC profile and its number of components.
    icc: Option<(Vec<u8>, u8)>,
    /// Stored size in pixels.
    width: u32,
    height: u32,
    /// How to turn the stored pixels upright.
    orientation: Orientation,
    /// Pixel density of the stored image (x, y).
    dpi: (f64, f64),
    original_jpeg: bool,
}

impl PageImage {
    fn stored_bytes(&self) -> u64 {
        let icc = self.icc.as_ref().map_or(0, |(p, _)| p.len());
        let smask = self.smask.as_ref().map_or(0, |s| s.content.len());
        (self.image.content.len() + smask + icc) as u64
    }
}

fn embeddable_image(path: &Path, limits: &Limits) -> CoreResult<PageImage> {
    let size = std::fs::metadata(path)?.len();
    limits.check_image_file(size)?;
    let bytes = std::fs::read(path)?;

    let format = image::guess_format(&bytes).ok();
    if format == Some(ImageFormat::Jpeg)
        && let Some(header) = jpeg::read_header(&bytes).filter(JpegHeader::embeddable)
    {
        return original_jpeg(&bytes, header, limits);
    }
    let lossy_source = match format {
        Some(ImageFormat::WebP) => !webp_is_lossless(&bytes),
        // A JPEG that can't be embedded as-is (rare: 12-bit, arithmetic…).
        Some(ImageFormat::Jpeg) => true,
        _ => false,
    };
    let dpi = match format {
        Some(ImageFormat::Png) => png_dpi(&bytes),
        _ => None,
    };
    let decoded = images::decode_bytes(&bytes, limits).map_err(|err| match err {
        // Keep the extension-based HEIC/RAW advice working for files.
        CoreError::UnsupportedFormat => images::decode_file(path, limits)
            .err()
            .unwrap_or(CoreError::UnsupportedFormat),
        other => other,
    })?;
    drop(bytes);
    decoded_image(
        &decoded,
        lossy_source,
        dpi.unwrap_or((DEFAULT_DPI, DEFAULT_DPI)),
    )
}

/// A JPEG stored with its original data: no quality loss.
fn original_jpeg(bytes: &[u8], header: JpegHeader, limits: &Limits) -> CoreResult<PageImage> {
    limits.check_image_dimensions(header.width, header.height)?;
    // Orientation and ICC come from the header; no pixels are decoded.
    let (orientation, icc) = match ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_decoder().ok())
    {
        Some(mut decoder) => (
            decoder.orientation().unwrap_or(Orientation::NoTransforms),
            decoder.icc_profile().ok().flatten(),
        ),
        None => (Orientation::NoTransforms, None),
    };
    let data = jpeg::strip_metadata(bytes).ok_or(CoreError::ImageMalformed)?;

    let mut dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => header.width,
        "Height" => header.height,
        "BitsPerComponent" => 8,
        "Filter" => "DCTDecode",
    };
    if header.components == 4 && header.adobe {
        // Adobe CMYK JPEGs store inverted values.
        dict.set(
            "Decode",
            [1, 0, 1, 0, 1, 0, 1, 0].map(Object::from).to_vec(),
        );
    }
    Ok(PageImage {
        image: Stream::new(dict, data).with_compression(false),
        smask: None,
        icc: icc
            .filter(|icc| icc_components(icc) == Some(header.components))
            .map(|icc| (icc, header.components)),
        width: header.width,
        height: header.height,
        orientation,
        dpi: header.dpi.unwrap_or((DEFAULT_DPI, DEFAULT_DPI)),
        original_jpeg: true,
    })
}

/// A decoded (already upright) image: colour plus optional alpha.
fn decoded_image(
    decoded: &images::Decoded,
    lossy_source: bool,
    dpi: (f64, f64),
) -> CoreResult<PageImage> {
    let image = &decoded.image;
    let (width, height) = (image.width(), image.height());
    let gray = !image.color().has_color();
    let alpha = (image.color().has_alpha() && !images::is_opaque(image)).then(|| {
        image
            .to_luma_alpha8()
            .pixels()
            .map(|p| p.0[1])
            .collect::<Vec<u8>>()
    });
    let (layout, pixels) = if gray {
        (Layout::Gray, image.to_luma8().into_raw())
    } else {
        (Layout::Rgb, image.to_rgb8().into_raw())
    };
    let components = if gray { 1 } else { 3 };
    let icc = decoded
        .icc_profile
        .clone()
        .filter(|icc| icc_components(icc) == Some(components))
        .map(|icc| (icc, components));

    let base = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => width,
        "Height" => height,
        "BitsPerComponent" => 8,
    };
    let image = if lossy_source {
        let prepared = Prepared {
            pixels,
            width,
            height,
            layout,
            icc_profile: None,
        };
        let jpeg = images::encode(&prepared, OutputFormat::Jpeg, REENCODE_QUALITY)?;
        let mut dict = base.clone();
        dict.set("Filter", "DCTDecode");
        Stream::new(dict, jpeg).with_compression(false)
    } else {
        flate_image(base.clone(), &pixels, width, components)?
    };
    let smask = match alpha {
        Some(alpha) => {
            let mut dict = base;
            dict.set("ColorSpace", "DeviceGray");
            Some(flate_image(dict, &alpha, width, 1)?)
        }
        None => None,
    };
    Ok(PageImage {
        image,
        smask,
        icc,
        width,
        height,
        orientation: Orientation::NoTransforms,
        dpi,
        original_jpeg: false,
    })
}

/// Lossless image stream: each row gets the PNG "Up" filter (difference to
/// the row above), then zlib. The filter typically makes photos and
/// gradients 20–40% smaller than plain zlib, and every PDF reader supports it
/// (`Predictor` ≥ 10 means per-row PNG filters).
fn flate_image(
    mut dict: Dictionary,
    pixels: &[u8],
    width: u32,
    components: u8,
) -> CoreResult<Stream> {
    let row = width as usize * usize::from(components);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let mut filtered = vec![0u8; row + 1];
    filtered[0] = 2; // PNG filter type "Up"
    let mut previous: &[u8] = &[];
    for current in pixels.chunks_exact(row) {
        for (i, &byte) in current.iter().enumerate() {
            let up = previous.get(i).copied().unwrap_or(0);
            filtered[i + 1] = byte.wrapping_sub(up);
        }
        encoder.write_all(&filtered)?;
        previous = current;
    }
    let data = encoder.finish()?;
    dict.set("Filter", "FlateDecode");
    dict.set(
        "DecodeParms",
        dictionary! {
            "Predictor" => 15,
            "Colors" => components,
            "BitsPerComponent" => 8,
            "Columns" => width,
        },
    );
    Ok(Stream::new(dict, data).with_compression(false))
}

/// Components an ICC profile describes, from its colour-space field.
fn icc_components(icc: &[u8]) -> Option<u8> {
    match icc.get(16..20)? {
        b"GRAY" => Some(1),
        b"RGB " => Some(3),
        b"CMYK" => Some(4),
        _ => None,
    }
}

/// Adds the image (and its mask and colour profile) and a page showing it.
fn add_page(doc: &mut Document, pages_id: ObjectId, img: PageImage) -> ObjectId {
    let place = placement(img.width, img.height, img.orientation, img.dpi);

    let mut image = img.image;
    image.dict.set(
        "ColorSpace",
        match img.icc {
            Some((profile, n)) => {
                let alternate = match n {
                    1 => "DeviceGray",
                    4 => "DeviceCMYK",
                    _ => "DeviceRGB",
                };
                let mut stream =
                    Stream::new(dictionary! { "N" => n, "Alternate" => alternate }, profile);
                let _ = stream.compress();
                Object::Array(vec!["ICCBased".into(), doc.add_object(stream).into()])
            }
            None => match components_of(&image) {
                4 => "DeviceCMYK".into(),
                1 => "DeviceGray".into(),
                _ => "DeviceRGB".into(),
            },
        },
    );
    if let Some(smask) = img.smask {
        image.dict.set("SMask", doc.add_object(smask));
    }
    let image_id = doc.add_object(image);

    let [a, b, c, d, e, f] = place.matrix;
    let content = format!(
        "q {} {} {} {} {} {} cm /Im0 Do Q",
        num(a),
        num(b),
        num(c),
        num(d),
        num(e),
        num(f)
    );
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
    doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), real(place.width), real(place.height)],
        "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image_id } },
        "Contents" => content_id,
    })
}

/// Colour components of an image stream, from its `DecodeParms` or the
/// JPEG it holds.
fn components_of(image: &Stream) -> u8 {
    if let Ok(Object::Dictionary(parms)) = image.dict.get(b"DecodeParms")
        && let Ok(Object::Integer(n)) = parms.get(b"Colors")
    {
        return u8::try_from(*n).unwrap_or(3);
    }
    jpeg::read_header(&image.content).map_or(3, |h| h.components)
}

/// Where an image goes on its page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    /// Page size in points (1/72 inch).
    pub width: f64,
    pub height: f64,
    /// `cm` matrix [a b c d e f] mapping the image's unit square to the page.
    pub matrix: [f64; 6],
}

/// Page size and drawing matrix for an image stored as `width` × `height`
/// that must be shown with `orientation` applied.
///
/// PDF draws an image into the unit square: stored column `u` (0 = left) and
/// row `v` (0 = bottom, i.e. the last stored row). Each EXIF orientation is
/// an affine map from (u, v) to the upright position (X, Y), also in the
/// unit square; scaling by the page size gives the `cm` matrix.
pub(crate) fn placement(
    width: u32,
    height: u32,
    orientation: Orientation,
    (dpi_x, dpi_y): (f64, f64),
) -> Placement {
    // (X, Y) = (a·u + c·v + e, b·u + d·v + f), per EXIF value.
    let (unit, swaps) = match orientation.to_exif() {
        2 => ([-1.0, 0.0, 0.0, 1.0, 1.0, 0.0], false), // mirror left-right
        3 => ([-1.0, 0.0, 0.0, -1.0, 1.0, 1.0], false), // rotate 180°
        4 => ([1.0, 0.0, 0.0, -1.0, 0.0, 1.0], false), // mirror top-bottom
        5 => ([0.0, -1.0, -1.0, 0.0, 1.0, 1.0], true), // transpose
        6 => ([0.0, -1.0, 1.0, 0.0, 0.0, 1.0], true),  // rotate 90° clockwise
        7 => ([0.0, 1.0, 1.0, 0.0, 0.0, 0.0], true),   // transverse
        8 => ([0.0, 1.0, -1.0, 0.0, 1.0, 0.0], true),  // rotate 90° anticlockwise
        _ => ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false),
    };
    // Upright size and density: sides swap for the quarter turns.
    let (w, h, dx, dy) = if swaps {
        (height, width, dpi_y, dpi_x)
    } else {
        (width, height, dpi_x, dpi_y)
    };
    let sane = |dpi: f64| {
        if dpi.is_finite() && dpi >= 1.0 {
            dpi
        } else {
            DEFAULT_DPI
        }
    };
    let mut page_w = f64::from(w) * 72.0 / sane(dx);
    let mut page_h = f64::from(h) * 72.0 / sane(dy);
    // Keep within what readers accept, preserving the aspect ratio.
    let shrink = (MAX_PAGE_POINTS / page_w.max(page_h)).min(1.0);
    let grow = (MIN_PAGE_POINTS / page_w.min(page_h)).max(1.0);
    let scale = if shrink < 1.0 { shrink } else { grow };
    page_w *= scale;
    page_h *= scale;

    let [a, b, c, d, e, f] = unit;
    Placement {
        width: page_w,
        height: page_h,
        matrix: [
            a * page_w,
            b * page_h,
            c * page_w,
            d * page_h,
            e * page_w,
            f * page_h,
        ],
    }
}

/// A number for a content stream: at most 4 decimals, no exponent, no "-0".
fn num(x: f64) -> String {
    let s = format!("{:.4}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

fn real(x: f64) -> Object {
    Object::Real((x * 10_000.0).round() as f32 / 10_000.0)
}

/// WebP stores lossless images in a `VP8L` chunk and lossy ones in `VP8 `.
fn webp_is_lossless(webp: &[u8]) -> bool {
    let mut pos = 12; // after "RIFF" size "WEBP"
    while let Some(chunk) = webp.get(pos..pos + 8) {
        match &chunk[..4] {
            b"VP8L" => return true,
            b"VP8 " => return false,
            _ => {}
        }
        let len = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
        pos += 8 + len + (len & 1);
    }
    false
}

/// Pixel density from a PNG's `pHYs` chunk (only when the unit is metres).
fn png_dpi(png: &[u8]) -> Option<(f64, f64)> {
    let mut pos = 8; // after the signature
    while let Some(head) = png.get(pos..pos + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let data = png.get(pos + 8..pos + 8 + len)?;
        match &head[4..8] {
            b"pHYs" if data.len() == 9 && data[8] == 1 => {
                let per_metre = |b: &[u8]| f64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                return Some((
                    per_metre(&data[0..4]) * 0.0254,
                    per_metre(&data[4..8]) * 0.0254,
                ));
            }
            b"IDAT" | b"IEND" => return None,
            _ => {}
        }
        pos += 12 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::test_support::{encode_png, gradient_rgb, jpeg_with_orientation, noop_ctx};
    use crate::pdf::jpeg::tests::{jfif, jpeg_with_segments};
    use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn build(inputs: &[PathBuf]) -> (Vec<u8>, PdfSummary) {
        let mut out = Vec::new();
        let summary = images_to_pdf(inputs, &mut out, &Limits::default(), &noop_ctx()).unwrap();
        (out, summary)
    }

    /// (page, image XObject) pairs in page order.
    fn pages(pdf: &[u8]) -> Vec<(Dictionary, Stream)> {
        let doc = Document::load_mem(pdf).unwrap();
        doc.get_pages()
            .values()
            .map(|&id| {
                let page = doc.get_dictionary(id).unwrap().clone();
                let resources = page.get(b"Resources").unwrap().as_dict().unwrap();
                let xobjects = resources.get(b"XObject").unwrap().as_dict().unwrap();
                let image_id = xobjects.get(b"Im0").unwrap().as_reference().unwrap();
                let image = doc
                    .get_object(image_id)
                    .unwrap()
                    .as_stream()
                    .unwrap()
                    .clone();
                (page, image)
            })
            .collect()
    }

    fn media_box(page: &Dictionary) -> Vec<f32> {
        page.get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_float().unwrap())
            .collect()
    }

    #[test]
    fn one_page_per_image_in_order_with_jpeg_data_kept() {
        let dir = tempfile::tempdir().unwrap();
        let jpeg = jpeg_with_segments(&[(0xE0, &jfif(1, 72, 72))]);
        let png = encode_png(&DynamicImage::ImageRgb8(gradient_rgb(30, 20)));
        let inputs = [
            write(dir.path(), "a.jpg", &jpeg),
            write(dir.path(), "b.png", &png),
        ];

        let (pdf, summary) = build(&inputs);
        assert_eq!(
            summary,
            PdfSummary {
                pages: 2,
                jpegs_kept: 1
            }
        );
        let pages = pages(&pdf);
        assert_eq!(pages.len(), 2);

        // Page 1: the JPEG, byte for byte (no metadata to strip here).
        let (page, image) = &pages[0];
        assert_eq!(
            image.dict.get(b"Filter").unwrap().as_name().unwrap(),
            b"DCTDecode"
        );
        assert_eq!(image.content, jpeg::strip_metadata(&jpeg).unwrap());
        // 24 x 16 px at 72 dpi = 24 x 16 pt.
        assert_eq!(media_box(page), [0.0, 0.0, 24.0, 16.0]);

        // Page 2: the PNG, lossless, at the default 96 dpi.
        let (page, image) = &pages[1];
        assert_eq!(
            image.dict.get(b"Filter").unwrap().as_name().unwrap(),
            b"FlateDecode"
        );
        assert_eq!(media_box(page), [0.0, 0.0, 22.5, 15.0]);
        let decoded = image.decompressed_content().unwrap();
        assert_eq!(
            decoded,
            gradient_rgb(30, 20).into_raw(),
            "lossless round trip"
        );
    }

    #[test]
    fn jpeg_metadata_never_reaches_the_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let jpeg = jpeg_with_segments(&[(0xE1, b"Exif\0\0GPS secret-location")]);
        let (pdf, _) = build(&[write(dir.path(), "a.jpg", &jpeg)]);
        assert!(!pdf.windows(15).any(|w| w == b"secret-location"));
        assert!(!pdf.windows(4).any(|w| w == b"a.jpg"), "file name leaked");
    }

    #[test]
    fn transparency_becomes_a_soft_mask() {
        let dir = tempfile::tempdir().unwrap();
        let mut img = RgbaImage::from_pixel(8, 8, Rgba([255, 0, 0, 255]));
        img.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        let png = encode_png(&DynamicImage::ImageRgba8(img));
        let (pdf, _) = build(&[write(dir.path(), "logo.png", &png)]);

        let doc = Document::load_mem(&pdf).unwrap();
        let (_, image) = &pages(&pdf)[0];
        let smask_id = image.dict.get(b"SMask").unwrap().as_reference().unwrap();
        let smask = doc.get_object(smask_id).unwrap().as_stream().unwrap();
        let alpha = smask.decompressed_content().unwrap();
        assert_eq!(alpha.len(), 64);
        assert_eq!((alpha[0], alpha[1]), (0, 255));
    }

    #[test]
    fn respects_density_and_keeps_pages_within_reader_limits() {
        // An A4 scan at 300 dpi: 2480 x 3508 px -> 595.2 x 841.9 pt.
        let scan = jpeg_with_segments(&[(0xE0, &jfif(1, 300, 300))]);
        let header = jpeg::read_header(&scan).unwrap();
        let p = placement(2480, 3508, Orientation::NoTransforms, header.dpi.unwrap());
        assert!((p.width - 595.2).abs() < 0.01 && (p.height - 841.92).abs() < 0.01);

        // A 30 000 px wide panorama at 96 dpi would be 22 500 pt: capped.
        let p = placement(30_000, 3_000, Orientation::NoTransforms, (96.0, 96.0));
        assert_eq!(p.width, MAX_PAGE_POINTS);
        assert!((p.height - 1_440.0).abs() < 0.01);
        // A 1 px line still gets a usable page.
        let p = placement(100, 1, Orientation::NoTransforms, (96.0, 96.0));
        assert!((p.height - MIN_PAGE_POINTS).abs() < 1e-9);
    }

    /// For every EXIF orientation, the page shows exactly what
    /// `image::apply_orientation` produces: each stored pixel lands on the
    /// upright pixel `image` puts it at.
    #[test]
    fn page_matrix_matches_exif_orientation_for_all_eight_values() {
        let (w, h) = (4u32, 3u32);
        let stored = RgbaImage::from_fn(w, h, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        for exif in 1..=8 {
            let orientation = Orientation::from_exif(exif).unwrap();
            let mut upright = DynamicImage::ImageRgba8(stored.clone());
            upright.apply_orientation(orientation);
            let p = placement(w, h, orientation, (72.0, 72.0));
            assert_eq!(
                (p.width, p.height),
                (upright.width() as f64, upright.height() as f64)
            );

            let [a, b, c, d, e, f] = p.matrix;
            for (x, y, px) in stored.enumerate_pixels() {
                // Pixel centre in image space: v counts up from the bottom row.
                let u = (f64::from(x) + 0.5) / f64::from(w);
                let v = 1.0 - (f64::from(y) + 0.5) / f64::from(h);
                let (px_x, px_y) = (a * u + c * v + e, b * u + d * v + f);
                // Page y counts up; image rows count down.
                let (col, row) = (px_x.floor() as u32, (p.height - px_y).floor() as u32);
                assert_eq!(
                    upright.get_pixel(col, row),
                    *px,
                    "EXIF {exif}, stored ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn rotated_jpegs_get_upright_pages_without_re_encoding() {
        let dir = tempfile::tempdir().unwrap();
        // Stored 4 x 2, tagged "rotate 90° clockwise": shown 2 x 4.
        let jpeg = jpeg_with_orientation(4, 2, 6);
        let (pdf, summary) = build(&[write(dir.path(), "phone.jpg", &jpeg)]);
        assert_eq!(summary.jpegs_kept, 1);
        let (page, image) = &pages(&pdf)[0];
        assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), 4);
        let mb = media_box(page);
        assert!(mb[3] > mb[2], "page is portrait: {mb:?}");
    }

    #[test]
    fn lossless_and_lossy_webp_are_stored_appropriately() {
        let dir = tempfile::tempdir().unwrap();
        let img = gradient_rgb(16, 16);
        let lossless = webp::Encoder::from_rgb(img.as_raw(), 16, 16)
            .encode_lossless()
            .to_vec();
        let lossy = webp::Encoder::from_rgb(img.as_raw(), 16, 16)
            .encode(80.0)
            .to_vec();
        assert!(webp_is_lossless(&lossless) && !webp_is_lossless(&lossy));

        let (pdf, summary) = build(&[
            write(dir.path(), "a.webp", &lossless),
            write(dir.path(), "b.webp", &lossy),
        ]);
        assert_eq!(summary.jpegs_kept, 0);
        let pages = pages(&pdf);
        let filter = |i: usize| {
            pages[i]
                .1
                .dict
                .get(b"Filter")
                .unwrap()
                .as_name()
                .unwrap()
                .to_vec()
        };
        assert_eq!(filter(0), b"FlateDecode");
        assert_eq!(filter(1), b"DCTDecode");
    }

    #[test]
    fn reads_png_density() {
        let mut png = encode_png(&DynamicImage::ImageRgb8(gradient_rgb(4, 4)));
        // Insert pHYs (11811 px/m = 300 dpi) after IHDR (8 + 25 bytes).
        let mut chunk = 9u32.to_be_bytes().to_vec();
        chunk.extend_from_slice(b"pHYs");
        chunk.extend_from_slice(&11_811u32.to_be_bytes());
        chunk.extend_from_slice(&11_811u32.to_be_bytes());
        chunk.push(1);
        chunk.extend_from_slice(&[0, 0, 0, 0]); // CRC (not checked here)
        png.splice(33..33, chunk);
        let (x, y) = png_dpi(&png).unwrap();
        assert!((x - 300.0).abs() < 0.01 && (y - 300.0).abs() < 0.01);
        assert_eq!(
            png_dpi(&encode_png(&DynamicImage::ImageRgb8(gradient_rgb(4, 4)))),
            None
        );
    }

    #[test]
    fn rejects_bad_inputs_and_enforces_limits() {
        let dir = tempfile::tempdir().unwrap();
        let mut out = Vec::new();
        let ctx = noop_ctx();
        assert_eq!(
            images_to_pdf(&[], &mut out, &Limits::default(), &ctx)
                .unwrap_err()
                .code(),
            "InvalidInput"
        );
        let heic = write(dir.path(), "IMG_0001.HEIC", b"not really an image");
        assert_eq!(
            images_to_pdf(&[heic], &mut out, &Limits::default(), &ctx).unwrap_err(),
            CoreError::HeicNotSupported
        );

        let png = write(
            dir.path(),
            "a.png",
            &encode_png(&DynamicImage::ImageRgb8(gradient_rgb(64, 64))),
        );
        let few_pages = Limits {
            max_pdf_pages: 1,
            ..Limits::default()
        };
        assert_eq!(
            images_to_pdf(&[png.clone(), png.clone()], &mut out, &few_pages, &ctx)
                .unwrap_err()
                .code(),
            "TooManyPages"
        );
        let tiny = Limits {
            max_pdf_bytes: 10,
            ..Limits::default()
        };
        assert_eq!(
            images_to_pdf(&[png], &mut out, &tiny, &ctx)
                .unwrap_err()
                .code(),
            "FileTooLarge"
        );
    }

    #[test]
    fn stops_when_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let png = write(
            dir.path(),
            "a.png",
            &encode_png(&DynamicImage::ImageRgb8(gradient_rgb(8, 8))),
        );
        let token = crate::job::CancelToken::new();
        token.cancel();
        let noop = |_: crate::job::Progress| {};
        let ctx = JobContext::new(token, &noop);
        let mut out = Vec::new();
        assert_eq!(
            images_to_pdf(&[png], &mut out, &Limits::default(), &ctx).unwrap_err(),
            CoreError::Cancelled
        );
        assert!(out.is_empty());
    }

    #[test]
    fn numbers_are_written_plainly() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(-0.00001), "0");
        assert_eq!(num(595.27559), "595.2756");
        assert_eq!(num(-24.5), "-24.5");
    }
}
