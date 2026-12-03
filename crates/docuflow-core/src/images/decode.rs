//! Decoding with input limits checked before any pixel data is allocated.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader};

use super::{ImageInfo, InputFormat};
use crate::error::{CoreError, CoreResult};
use crate::limits::Limits;

/// A decoded image, already rotated upright.
#[derive(Debug)]
pub struct Decoded {
    pub image: DynamicImage,
    /// Embedded ICC colour profile, carried over to outputs.
    pub icc_profile: Option<Vec<u8>>,
    pub info: ImageInfo,
}

pub fn decode_file(path: &Path, limits: &Limits) -> CoreResult<Decoded> {
    let mut file = File::open(path)?;
    limits.check_image_file(file.metadata()?.len())?;
    let mut head = Vec::with_capacity(HEAD_LEN);
    (&mut file).take(HEAD_LEN as u64).read_to_end(&mut head)?;
    file.seek(SeekFrom::Start(0))?;
    decode_reader(BufReader::new(file), &head, path.extension(), limits)
}

pub fn decode_bytes(bytes: &[u8], limits: &Limits) -> CoreResult<Decoded> {
    limits.check_image_file(bytes.len() as u64)?;
    decode_reader(Cursor::new(bytes), bytes, None, limits)
}

/// Bytes read up front to recognise formats we don't support.
const HEAD_LEN: usize = 64;

fn decode_reader<R: BufRead + Seek>(
    reader: R,
    head: &[u8],
    extension: Option<&OsStr>,
    limits: &Limits,
) -> CoreResult<Decoded> {
    // Sniff the format from the content; the extension is only used to
    // explain why a file isn't supported.
    let mut reader = ImageReader::new(reader).with_guessed_format()?;
    let format = match reader.format() {
        Some(ImageFormat::Jpeg) => InputFormat::Jpeg,
        Some(ImageFormat::Png) => InputFormat::Png,
        Some(ImageFormat::WebP) => InputFormat::Webp,
        _ => return Err(unsupported(head, extension)),
    };
    // Belt and braces: `image` also refuses allocations above this.
    let mut image_limits = image::Limits::default();
    image_limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(image_limits);

    let mut decoder = reader.into_decoder().map_err(decode_err)?;
    let (width, height) = decoder.dimensions();
    // Checked from the header, before decoding: stops decompression bombs.
    limits.check_image_dimensions(width, height)?;

    let orientation = decoder.orientation().map_err(decode_err)?;
    let icc_profile = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|err| match err {
        ImageError::Limits(_) => CoreError::ImageTooLarge {
            limit_pixels: limits.max_image_pixels,
            actual_pixels: u64::from(width) * u64::from(height),
        },
        other => decode_err(other),
    })?;
    image.apply_orientation(orientation);

    let info = ImageInfo {
        format,
        width: image.width(),
        height: image.height(),
        has_alpha: image.color().has_alpha(),
    };
    Ok(Decoded {
        image,
        icc_profile,
        info,
    })
}

/// Picks the most helpful error for a file we can't read.
fn unsupported(head: &[u8], extension: Option<&OsStr>) -> CoreError {
    let ext = extension
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    // Canon CR3 is an ISO media file like HEIC, so check it first.
    if iso_brands(head).any(|b| b == *b"crx ") || RAW_EXTENSIONS.contains(&ext.as_str()) {
        CoreError::RawNotSupported
    } else if iso_brands(head).any(|b| HEIC_BRANDS.contains(&&b))
        || matches!(ext.as_str(), "heic" | "heif" | "hif")
    {
        CoreError::HeicNotSupported
    } else {
        CoreError::UnsupportedFormat
    }
}

/// HEVC-coded HEIF brands (AVIF's `avif`/`avis` are deliberately absent).
const HEIC_BRANDS: &[&[u8; 4]] = &[
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"hevm", b"hevs",
];

/// Camera RAW extensions. Most RAW formats are TIFF-based, so the content
/// alone can't tell them apart from a plain TIFF.
const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "ari", "arw", "bay", "cr2", "cr3", "crw", "dcr", "dng", "erf", "fff", "iiq", "kdc",
    "mef", "mos", "mrw", "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf",
    "srw", "x3f",
];

/// Major and compatible brands of an ISO base media file (`ftyp` box).
fn iso_brands(head: &[u8]) -> impl Iterator<Item = [u8; 4]> + '_ {
    let is_ftyp = head.get(4..8) == Some(b"ftyp");
    let size = head
        .get(0..4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .unwrap_or(0);
    let body = if is_ftyp {
        head.get(8..size.clamp(8, head.len())).unwrap_or(&[])
    } else {
        &[]
    };
    // Layout: major brand, minor version, then compatible brands.
    let (brands, _) = body.as_chunks::<4>();
    brands
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, b)| *b)
}

/// 100 MP at 8 bytes per pixel (16-bit RGBA) would be 800 MiB; we stop at
/// 512 MiB, which still fits 100 MP of 8-bit RGBA.
pub(crate) const MAX_DECODE_ALLOC: u64 = 512 * 1024 * 1024;

fn decode_err(err: ImageError) -> CoreError {
    match err {
        ImageError::Unsupported(_) => CoreError::UnsupportedFormat,
        // The decoder reports a truncated or garbled stream as an io error.
        ImageError::IoError(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidData
            ) =>
        {
            CoreError::ImageMalformed
        }
        ImageError::IoError(io) => io.into(),
        ImageError::Limits(_) => CoreError::ImageMalformed,
        ImageError::Decoding(_) | ImageError::Parameter(_) => CoreError::ImageMalformed,
        ImageError::Encoding(_) => CoreError::Internal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::test_support::{encode_png, gradient_rgb};

    #[test]
    fn decodes_and_describes_a_png() {
        let png = encode_png(&DynamicImage::ImageRgb8(gradient_rgb(64, 32)));
        let decoded = decode_bytes(&png, &Limits::default()).unwrap();
        assert_eq!(
            decoded.info,
            ImageInfo {
                format: InputFormat::Png,
                width: 64,
                height: 32,
                has_alpha: false
            }
        );
    }

    #[test]
    fn rejects_unknown_formats() {
        let err = decode_bytes(b"GIF89a not supported", &Limits::default()).unwrap_err();
        assert_eq!(err, CoreError::UnsupportedFormat);
    }

    fn ftyp(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
        let mut body = major.to_vec();
        body.extend_from_slice(&[0, 0, 0, 0]);
        for b in compatible {
            body.extend_from_slice(*b);
        }
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(b"ftyp");
        out.extend_from_slice(&body);
        out.extend_from_slice(&[0; 32]); // start of the next box
        out
    }

    #[test]
    fn recognises_heic_by_content() {
        for file in [
            ftyp(b"heic", &[b"mif1", b"heic"]),
            ftyp(b"mif1", &[b"mif1", b"heic"]),
        ] {
            assert_eq!(
                decode_bytes(&file, &Limits::default()).unwrap_err(),
                CoreError::HeicNotSupported
            );
        }
        // AVIF shares the container but isn't HEVC.
        let avif = ftyp(b"avif", &[b"mif1", b"avif"]);
        assert_eq!(
            decode_bytes(&avif, &Limits::default()).unwrap_err(),
            CoreError::UnsupportedFormat
        );
    }

    #[test]
    fn recognises_raw_by_content_and_extension() {
        let cr3 = ftyp(b"crx ", &[b"crx ", b"isom"]);
        assert_eq!(
            decode_bytes(&cr3, &Limits::default()).unwrap_err(),
            CoreError::RawNotSupported
        );

        let dir = tempfile::tempdir().unwrap();
        let tiff_based = b"II*\0\x08\0\0\0 rest of a TIFF-based RAW file";
        for (name, expected) in [
            ("DSC_0001.NEF", CoreError::RawNotSupported),
            ("IMG_0001.dng", CoreError::RawNotSupported),
            ("scan.tiff", CoreError::UnsupportedFormat),
            ("IMG_0002.HEIC", CoreError::HeicNotSupported),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, tiff_based).unwrap();
            assert_eq!(
                decode_file(&path, &Limits::default()).unwrap_err(),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn rejects_truncated_files() {
        let png = encode_png(&DynamicImage::ImageRgb8(gradient_rgb(64, 64)));
        let err = decode_bytes(&png[..png.len() / 2], &Limits::default()).unwrap_err();
        assert_eq!(err, CoreError::ImageMalformed);
    }

    #[test]
    fn checks_dimensions_before_decoding() {
        let png = encode_png(&DynamicImage::ImageRgb8(gradient_rgb(200, 100)));
        let limits = Limits {
            max_image_pixels: 10_000,
            ..Limits::default()
        };
        let err = decode_bytes(&png, &limits).unwrap_err();
        assert_eq!(
            err,
            CoreError::ImageTooLarge {
                limit_pixels: 10_000,
                actual_pixels: 20_000
            }
        );
    }

    #[test]
    fn checks_file_size() {
        let limits = Limits {
            max_image_bytes: 4,
            ..Limits::default()
        };
        assert_eq!(
            decode_bytes(b"12345", &limits).unwrap_err().code(),
            "FileTooLarge"
        );
    }

    #[test]
    fn applies_exif_orientation() {
        // A 4x2 JPEG tagged "rotate 90° clockwise" must come out 2x4.
        let jpeg = crate::images::test_support::jpeg_with_orientation(4, 2, 6);
        let decoded = decode_bytes(&jpeg, &Limits::default()).unwrap();
        assert_eq!((decoded.info.width, decoded.info.height), (2, 4));
    }
}
