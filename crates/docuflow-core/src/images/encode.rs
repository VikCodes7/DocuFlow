//! Lossy encoders: JPEG with `mozjpeg`, WebP with `libwebp`.
//!
//! Pixels are converted once with [`prepare`], then encoded at many quality
//! levels during the target-size search.

use std::panic::{AssertUnwindSafe, catch_unwind};

use image::{DynamicImage, Rgb, RgbImage};

use super::OutputFormat;
use super::decode::Decoded;
use crate::error::{CoreError, CoreResult};

/// Largest width or height each format can store.
pub fn max_side(format: OutputFormat) -> u32 {
    match format {
        OutputFormat::Jpeg => 65_500,
        OutputFormat::Webp => 16_383,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Gray,
    Rgb,
    Rgba,
}

impl Layout {
    fn channels(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

/// Pixels in the layout the encoder wants, plus a matching ICC profile.
#[derive(Debug)]
pub struct Prepared {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub layout: Layout,
    pub icc_profile: Option<Vec<u8>>,
}

pub fn prepare(decoded: &Decoded, format: OutputFormat) -> CoreResult<Prepared> {
    let image = &decoded.image;
    let (width, height) = (image.width(), image.height());
    let limit = max_side(format);
    if width > limit || height > limit {
        return Err(CoreError::TooLargeForFormat { max_side: limit });
    }

    let is_gray = !image.color().has_color();
    let has_alpha = image.color().has_alpha() && !is_opaque(image);

    let (layout, pixels) = match (format, is_gray, has_alpha) {
        // JPEG has no transparency: put transparent areas on white.
        (OutputFormat::Jpeg, _, true) => (Layout::Rgb, flatten_on_white(image).into_raw()),
        // Grayscale JPEGs are smaller and look identical.
        (OutputFormat::Jpeg, true, false) => (Layout::Gray, image.to_luma8().into_raw()),
        (OutputFormat::Webp, _, true) => (Layout::Rgba, image.to_rgba8().into_raw()),
        _ => (Layout::Rgb, image.to_rgb8().into_raw()),
    };

    let icc_profile = decoded
        .icc_profile
        .clone()
        .filter(|icc| icc_matches(icc, layout));

    Ok(Prepared {
        pixels,
        width,
        height,
        layout,
        icc_profile,
    })
}

/// `quality` is 1–100.
pub fn encode(prepared: &Prepared, format: OutputFormat, quality: u8) -> CoreResult<Vec<u8>> {
    match format {
        OutputFormat::Jpeg => encode_jpeg(prepared, quality),
        OutputFormat::Webp => encode_webp(prepared, quality),
    }
}

fn encode_jpeg(p: &Prepared, quality: u8) -> CoreResult<Vec<u8>> {
    let color_space = match p.layout {
        Layout::Gray => mozjpeg::ColorSpace::JCS_GRAYSCALE,
        Layout::Rgb => mozjpeg::ColorSpace::JCS_RGB,
        Layout::Rgba => return Err(CoreError::Internal),
    };
    // mozjpeg reports errors by unwinding; turn that back into an error.
    catch_unwind(AssertUnwindSafe(|| -> std::io::Result<Vec<u8>> {
        // Defaults are mozjpeg's "max compression" profile: progressive,
        // trellis quantisation, optimised Huffman tables.
        let mut comp = mozjpeg::Compress::new(color_space);
        comp.set_size(p.width as usize, p.height as usize);
        comp.set_quality(f32::from(quality));
        let mut started = comp.start_compress(Vec::new())?;
        if let Some(icc) = &p.icc_profile {
            for marker in icc_app2_markers(icc) {
                started.write_marker(mozjpeg::Marker::APP(2), &marker);
            }
        }
        started.write_scanlines(&p.pixels)?;
        started.finish()
    }))
    .map_err(|_| CoreError::Internal)?
    .map_err(|_| CoreError::Internal)
}

fn encode_webp(p: &Prepared, quality: u8) -> CoreResult<Vec<u8>> {
    let layout = match p.layout {
        Layout::Rgb => webp::PixelLayout::Rgb,
        Layout::Rgba => webp::PixelLayout::Rgba,
        Layout::Gray => return Err(CoreError::Internal),
    };
    debug_assert_eq!(
        p.pixels.len(),
        p.width as usize * p.height as usize * p.layout.channels()
    );
    let mut config = webp::WebPConfig::new().map_err(|_| CoreError::Internal)?;
    config.quality = f32::from(quality);
    config.method = 4; // libwebp's default speed/size trade-off
    config.alpha_compression = 1;
    let encoded = webp::Encoder::new(&p.pixels, layout, p.width, p.height)
        .encode_advanced(&config)
        .map_err(|_| CoreError::Internal)?;
    let bytes = encoded.to_vec();
    Ok(match &p.icc_profile {
        Some(icc) => webp_with_icc(bytes, icc, p.width, p.height)?,
        None => bytes,
    })
}

pub(crate) fn is_opaque(image: &DynamicImage) -> bool {
    match image {
        DynamicImage::ImageLumaA8(i) => i.pixels().all(|p| p.0[1] == u8::MAX),
        DynamicImage::ImageRgba8(i) => i.pixels().all(|p| p.0[3] == u8::MAX),
        DynamicImage::ImageLumaA16(i) => i.pixels().all(|p| p.0[1] == u16::MAX),
        DynamicImage::ImageRgba16(i) => i.pixels().all(|p| p.0[3] == u16::MAX),
        other => !other.color().has_alpha(),
    }
}

fn flatten_on_white(image: &DynamicImage) -> RgbImage {
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let blend =
            |c: u8| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a)) + 127) / 255) as u8;
        Rgb([blend(r), blend(g), blend(b)])
    })
}

/// Splits an ICC profile into JPEG APP2 segments. Sequence numbers start at
/// 1 as the ICC spec requires; `mozjpeg::write_icc_profile` (0.10.13) starts
/// at 0, which most readers reject, silently dropping the profile.
fn icc_app2_markers(icc: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    const MAX_DATA: usize = 65_533 - 14;
    let count = icc.len().div_ceil(MAX_DATA);
    icc.chunks(MAX_DATA).enumerate().map(move |(i, chunk)| {
        let mut marker = Vec::with_capacity(chunk.len() + 14);
        marker.extend_from_slice(b"ICC_PROFILE\0");
        marker.extend([(i + 1) as u8, count as u8]);
        marker.extend_from_slice(chunk);
        marker
    })
}

/// An ICC profile only applies if its colour space matches the pixels
/// (e.g. a CMYK profile must be dropped once the JPEG is decoded to RGB).
pub(crate) fn icc_matches(icc: &[u8], layout: Layout) -> bool {
    let Some(space) = icc.get(16..20) else {
        return false;
    };
    // JPEG APP2 markers can carry up to 255 chunks of ~64 KB.
    let fits = !icc.is_empty() && icc.len() < 255 * 65_000;
    fits && match layout {
        Layout::Gray => space == b"GRAY",
        Layout::Rgb | Layout::Rgba => space == b"RGB ",
    }
}

/// Adds an `ICCP` chunk to a WebP file, switching it to the extended (VP8X)
/// container if needed. libwebp's simple encoder API can't write one.
fn webp_with_icc(webp: Vec<u8>, icc: &[u8], width: u32, height: u32) -> CoreResult<Vec<u8>> {
    const ICC_FLAG: u8 = 0x20;
    if webp.len() < 20 || &webp[0..4] != b"RIFF" || &webp[8..12] != b"WEBP" {
        return Err(CoreError::Internal);
    }
    let chunks = &webp[12..];

    let mut out = Vec::with_capacity(webp.len() + icc.len() + 32);
    out.extend_from_slice(b"RIFF\0\0\0\0WEBP");
    if &chunks[0..4] == b"VP8X" {
        // Already extended (e.g. has alpha): set the flag, insert after VP8X.
        let vp8x_len = 8 + 10;
        let mut vp8x = chunks[..vp8x_len].to_vec();
        vp8x[8] |= ICC_FLAG;
        out.extend_from_slice(&vp8x);
        push_chunk(&mut out, b"ICCP", icc);
        out.extend_from_slice(&chunks[vp8x_len..]);
    } else {
        let mut vp8x = [0u8; 10];
        vp8x[0] = ICC_FLAG;
        vp8x[4..7].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
        vp8x[7..10].copy_from_slice(&(height - 1).to_le_bytes()[..3]);
        push_chunk(&mut out, b"VP8X", &vp8x);
        push_chunk(&mut out, b"ICCP", icc);
        out.extend_from_slice(chunks);
    }
    let riff_size = u32::try_from(out.len() - 8).map_err(|_| CoreError::Internal)?;
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    Ok(out)
}

fn push_chunk(out: &mut Vec<u8>, fourcc: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(fourcc);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::test_support::{fake_icc, gradient_rgb};
    use crate::images::{InputFormat, decode_bytes};
    use crate::limits::Limits;
    use image::{GrayImage, ImageDecoder, Luma, Rgba, RgbaImage};

    fn decoded(image: DynamicImage, icc: Option<Vec<u8>>) -> Decoded {
        let info = crate::images::ImageInfo {
            format: InputFormat::Png,
            width: image.width(),
            height: image.height(),
            has_alpha: image.color().has_alpha(),
        };
        Decoded {
            image,
            icc_profile: icc,
            info,
        }
    }

    #[test]
    fn jpeg_round_trips_with_icc_profile() {
        let icc = fake_icc(b"RGB ");
        let d = decoded(
            DynamicImage::ImageRgb8(gradient_rgb(64, 48)),
            Some(icc.clone()),
        );
        let bytes = encode(
            &prepare(&d, OutputFormat::Jpeg).unwrap(),
            OutputFormat::Jpeg,
            80,
        )
        .unwrap();

        let back = decode_bytes(&bytes, &Limits::default()).unwrap();
        assert_eq!(back.info.format, InputFormat::Jpeg);
        assert_eq!((back.info.width, back.info.height), (64, 48));
        assert_eq!(back.icc_profile, Some(icc));
    }

    #[test]
    fn webp_round_trips_with_icc_profile_with_and_without_alpha() {
        let icc = fake_icc(b"RGB ");
        let opaque = DynamicImage::ImageRgb8(gradient_rgb(40, 30));
        let mut translucent = RgbaImage::from_pixel(40, 30, Rgba([10, 200, 30, 255]));
        translucent.put_pixel(0, 0, Rgba([0, 0, 0, 0]));

        for (image, alpha) in [
            (opaque, false),
            (DynamicImage::ImageRgba8(translucent), true),
        ] {
            let d = decoded(image, Some(icc.clone()));
            let p = prepare(&d, OutputFormat::Webp).unwrap();
            assert_eq!(p.layout == Layout::Rgba, alpha);
            let bytes = encode(&p, OutputFormat::Webp, 75).unwrap();

            let mut decoder =
                image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
            assert_eq!(decoder.icc_profile().unwrap(), Some(icc.clone()));
            let back = DynamicImage::from_decoder(decoder).unwrap();
            assert_eq!((back.width(), back.height()), (40, 30));
            assert_eq!(back.color().has_alpha(), alpha);
        }
    }

    #[test]
    fn large_icc_profiles_span_several_jpeg_markers() {
        let mut icc = fake_icc(b"RGB ");
        icc.resize(150_000, 7); // needs 3 APP2 segments
        let d = decoded(
            DynamicImage::ImageRgb8(gradient_rgb(16, 16)),
            Some(icc.clone()),
        );
        let bytes = encode(
            &prepare(&d, OutputFormat::Jpeg).unwrap(),
            OutputFormat::Jpeg,
            80,
        )
        .unwrap();
        assert_eq!(
            decode_bytes(&bytes, &Limits::default())
                .unwrap()
                .icc_profile,
            Some(icc)
        );
    }

    #[test]
    fn jpeg_flattens_transparency_onto_white() {
        let mut img = RgbaImage::from_pixel(16, 16, Rgba([0, 0, 0, 0]));
        img.put_pixel(0, 0, Rgba([0, 0, 0, 255]));
        let p = prepare(
            &decoded(DynamicImage::ImageRgba8(img), None),
            OutputFormat::Jpeg,
        )
        .unwrap();
        assert_eq!(p.layout, Layout::Rgb);
        assert_eq!(&p.pixels[..3], &[0, 0, 0]);
        assert_eq!(&p.pixels[3..6], &[255, 255, 255]);
    }

    #[test]
    fn opaque_alpha_is_dropped_and_gray_stays_gray() {
        let opaque = RgbaImage::from_pixel(8, 8, Rgba([1, 2, 3, 255]));
        let p = prepare(
            &decoded(DynamicImage::ImageRgba8(opaque), None),
            OutputFormat::Webp,
        )
        .unwrap();
        assert_eq!(p.layout, Layout::Rgb);

        let gray = GrayImage::from_pixel(8, 8, Luma([128]));
        let p = prepare(
            &decoded(DynamicImage::ImageLuma8(gray), None),
            OutputFormat::Jpeg,
        )
        .unwrap();
        assert_eq!(p.layout, Layout::Gray);
        assert!(encode(&p, OutputFormat::Jpeg, 80).is_ok());
    }

    #[test]
    fn mismatched_icc_profiles_are_dropped() {
        let d = decoded(
            DynamicImage::ImageRgb8(gradient_rgb(8, 8)),
            Some(fake_icc(b"CMYK")),
        );
        assert!(
            prepare(&d, OutputFormat::Jpeg)
                .unwrap()
                .icc_profile
                .is_none()
        );
    }

    #[test]
    fn rejects_images_too_large_for_webp() {
        let d = decoded(DynamicImage::ImageLuma8(GrayImage::new(16_384, 1)), None);
        assert_eq!(
            prepare(&d, OutputFormat::Webp).unwrap_err(),
            CoreError::TooLargeForFormat { max_side: 16_383 }
        );
    }
}
