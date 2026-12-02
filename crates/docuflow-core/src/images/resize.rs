//! Resizing by pixel dimensions (doc §4.2), with `fast_image_resize`.
//!
//! The caller works out the exact output size (pixels, percentage, aspect
//! ratio are UI concerns) and passes it as [`Dimensions`]. Resizing keeps the
//! pixel format, so 16-bit and transparent images stay that way, and
//! filters in premultiplied alpha so transparent edges don't get dark fringes.

use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::DynamicImage;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use serde::{Deserialize, Serialize};
use specta::Type;

use super::decode::{Decoded, MAX_DECODE_ALLOC};
use super::encode::{Layout, encode, icc_matches, prepare};
use super::{InputFormat, OutputFormat};
use crate::error::{CoreError, CoreResult};
use crate::limits::Limits;

/// Quality used to re-save resized JPEG and WebP images. High enough that
/// resizing doesn't visibly cost quality; use compression to shrink further.
pub const RESIZE_QUALITY: u8 = 90;

/// Largest PNG that gets thorough compression (see [`encode_png`]).
const PNG_THOROUGH_MAX_PIXELS: u64 = 12_000_000;

/// Exact output size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Dimensions {
    pub width: u32,
    pub height: u32,
}

/// Largest width or height a resized image may have in its own format.
pub fn max_side_for(format: InputFormat) -> u32 {
    match format {
        InputFormat::Jpeg => super::max_side(OutputFormat::Jpeg),
        InputFormat::Webp => super::max_side(OutputFormat::Webp),
        // PNG allows 2^31 - 1; the pixel limit stops long before that.
        InputFormat::Png => i32::MAX as u32,
    }
}

/// Checks a requested size before any work is done.
pub fn check_dimensions(to: Dimensions, max_side: u32, limits: &Limits) -> CoreResult<()> {
    if to.width == 0 || to.height == 0 {
        return Err(CoreError::invalid_input(
            "width and height must be at least 1 pixel",
        ));
    }
    if to.width > max_side || to.height > max_side {
        return Err(CoreError::TooLargeForFormat { max_side });
    }
    limits.check_image_dimensions(to.width, to.height)
}

/// Resizes to exactly `to`. Takes the image by value so the original pixels
/// are freed as soon as the resized ones exist.
pub fn resize(decoded: Decoded, to: Dimensions) -> CoreResult<Decoded> {
    let Decoded {
        image,
        icc_profile,
        info,
    } = decoded;
    if (image.width(), image.height()) == (to.width, to.height) {
        return Ok(Decoded {
            image,
            icc_profile,
            info,
        });
    }

    let mut source = image;
    let pixels = u64::from(to.width) * u64::from(to.height);
    if pixels * u64::from(source.color().bytes_per_pixel()) > MAX_DECODE_ALLOC {
        // Only reachable when enlarging a 16-bit image close to the pixel
        // limit: 8 bits per channel keeps the output buffer within budget.
        source = to_8_bit(&source);
    }

    let mut resized = DynamicImage::new(to.width, to.height, source.color());
    // Lanczos3 is sharp when shrinking and smooth when enlarging.
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    Resizer::new()
        .resize(&source, &mut resized, &options)
        .map_err(|_| CoreError::Internal)?;
    drop(source);

    Ok(Decoded {
        info: super::ImageInfo {
            width: to.width,
            height: to.height,
            ..info
        },
        image: resized,
        icc_profile,
    })
}

fn to_8_bit(image: &DynamicImage) -> DynamicImage {
    let color = image.color();
    match (color.has_color(), color.has_alpha()) {
        (false, false) => DynamicImage::ImageLuma8(image.to_luma8()),
        (false, true) => DynamicImage::ImageLumaA8(image.to_luma_alpha8()),
        (true, false) => DynamicImage::ImageRgb8(image.to_rgb8()),
        (true, true) => DynamicImage::ImageRgba8(image.to_rgba8()),
    }
}

/// Saves an image in its original format: JPEG and WebP at
/// [`RESIZE_QUALITY`], PNG losslessly. Metadata is dropped, the ICC colour
/// profile kept (see the module docs of [`super`]).
pub fn encode_original_format(decoded: &Decoded) -> CoreResult<Vec<u8>> {
    let lossy = |format| encode(&prepare(decoded, format)?, format, RESIZE_QUALITY);
    match decoded.info.format {
        InputFormat::Jpeg => lossy(OutputFormat::Jpeg),
        InputFormat::Webp => lossy(OutputFormat::Webp),
        InputFormat::Png => encode_png(decoded),
    }
}

fn encode_png(decoded: &Decoded) -> CoreResult<Vec<u8>> {
    let image = &decoded.image;
    let mut out = Vec::new();
    // Default compression costs ~0.2 s per megapixel; above the threshold,
    // Fast saves in well under a second but files are ~35% larger.
    let pixels = u64::from(image.width()) * u64::from(image.height());
    let compression = if pixels > PNG_THOROUGH_MAX_PIXELS {
        CompressionType::Fast
    } else {
        CompressionType::Default
    };
    let mut encoder = PngEncoder::new_with_quality(&mut out, compression, PngFilter::Adaptive);
    let layout = if image.color().has_color() {
        Layout::Rgb
    } else {
        Layout::Gray
    };
    if let Some(icc) = decoded
        .icc_profile
        .clone()
        .filter(|icc| icc_matches(icc, layout))
    {
        use image::ImageEncoder;
        // A profile the encoder rejects is dropped, not fatal.
        let _ = encoder.set_icc_profile(icc);
    }
    image
        .write_with_encoder(encoder)
        .map_err(|_| CoreError::Internal)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::ImageInfo;
    use crate::images::decode_bytes;
    use crate::images::test_support::{decoded_photo_like, fake_icc, gradient_rgb};
    use image::{ImageDecoder, Rgba, RgbaImage};

    fn dims(width: u32, height: u32) -> Dimensions {
        Dimensions { width, height }
    }

    fn decoded(image: DynamicImage, format: InputFormat, icc: Option<Vec<u8>>) -> Decoded {
        let info = ImageInfo {
            format,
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
    fn resizes_to_exact_dimensions_in_every_format() {
        for format in [InputFormat::Jpeg, InputFormat::Png, InputFormat::Webp] {
            let d = decoded(
                DynamicImage::ImageRgb8(gradient_rgb(400, 300)),
                format,
                None,
            );
            for to in [dims(200, 150), dims(123, 45), dims(800, 600)] {
                let resized = resize(decoded(d.image.clone(), format, None), to).unwrap();
                assert_eq!(
                    (resized.info.width, resized.info.height),
                    (to.width, to.height)
                );
                let bytes = encode_original_format(&resized).unwrap();
                let back = decode_bytes(&bytes, &Limits::default()).unwrap();
                assert_eq!(back.info.format, format);
                assert_eq!((back.info.width, back.info.height), (to.width, to.height));
            }
        }
    }

    #[test]
    fn keeps_colours_when_shrinking() {
        // A flat colour must stay that colour: no darkening or shifts.
        let flat = RgbaImage::from_pixel(64, 64, Rgba([200, 100, 50, 255]));
        let d = decoded(DynamicImage::ImageRgba8(flat), InputFormat::Png, None);
        let out = resize(d, dims(10, 10)).unwrap().image.to_rgba8();
        assert!(out.pixels().all(|p| p.0 == [200, 100, 50, 255]));
    }

    #[test]
    fn transparent_edges_get_no_dark_fringe() {
        // Left half opaque white, right half fully transparent black: with
        // straight (not premultiplied) alpha the blend would turn grey.
        let img = RgbaImage::from_fn(64, 8, |x, _| {
            if x < 32 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let d = decoded(DynamicImage::ImageRgba8(img), InputFormat::Png, None);
        let out = resize(d, dims(16, 2)).unwrap().image.to_rgba8();
        for p in out.pixels().filter(|p| p.0[3] > 0) {
            assert!(p.0[0] >= 250, "fringe colour {:?}", p.0);
        }
    }

    #[test]
    fn png_keeps_16_bit_alpha_and_icc_profile() {
        let icc = fake_icc(b"RGB ");
        let img =
            image::ImageBuffer::from_pixel(32, 32, Rgba::<u16>([60_000, 1_000, 30_000, 40_000]));
        let d = decoded(
            DynamicImage::ImageRgba16(img),
            InputFormat::Png,
            Some(icc.clone()),
        );
        let resized = resize(d, dims(16, 16)).unwrap();
        let bytes = encode_original_format(&resized).unwrap();

        let mut decoder =
            image::codecs::png::PngDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(decoder.icc_profile().unwrap(), Some(icc));
        let back = DynamicImage::from_decoder(decoder).unwrap();
        assert_eq!(back.color(), image::ColorType::Rgba16);
        // Exact to within rounding of the premultiplied-alpha round trip.
        let got = back.as_rgba16().unwrap().get_pixel(8, 8).0;
        for (got, want) in got.into_iter().zip([60_000u16, 1_000, 30_000, 40_000]) {
            assert!(got.abs_diff(want) <= 2, "{got} vs {want}");
        }
    }

    #[test]
    fn same_size_is_returned_untouched() {
        let d = decoded_photo_like(50, 40);
        let before = d.image.clone();
        assert_eq!(resize(d, dims(50, 40)).unwrap().image, before);
    }

    #[test]
    fn checks_requested_dimensions() {
        let limits = Limits::default();
        let jpeg = max_side_for(InputFormat::Jpeg);
        assert!(check_dimensions(dims(1, 1), jpeg, &limits).is_ok());
        assert_eq!(
            check_dimensions(dims(0, 10), jpeg, &limits)
                .unwrap_err()
                .code(),
            "InvalidInput"
        );
        assert_eq!(
            check_dimensions(dims(16_384, 10), max_side_for(InputFormat::Webp), &limits)
                .unwrap_err(),
            CoreError::TooLargeForFormat { max_side: 16_383 }
        );
        assert_eq!(
            check_dimensions(
                dims(20_000, 20_000),
                max_side_for(InputFormat::Png),
                &limits
            )
            .unwrap_err()
            .code(),
            "ImageTooLarge"
        );
    }
}
