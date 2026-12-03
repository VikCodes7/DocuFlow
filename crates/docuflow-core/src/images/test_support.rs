//! Synthetic test images, so the test suite needs no binary fixtures.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

use super::decode::Decoded;
use super::{ImageInfo, InputFormat};
use crate::job::{CancelToken, JobContext, Progress};

fn noop(_: Progress) {}

pub fn noop_ctx() -> JobContext<'static> {
    JobContext::new(CancelToken::new(), &noop)
}

pub fn gradient_rgb(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        Rgb([
            (x * 255 / width.max(1)) as u8,
            (y * 255 / height.max(1)) as u8,
            128,
        ])
    })
}

/// Smooth areas, edges and fine noise: compresses roughly like a photo,
/// unlike a pure gradient (too easy) or pure noise (incompressible).
pub fn photo_like(width: u32, height: u32) -> RgbImage {
    let mut seed = 0x2545_f491_u32;
    RgbImage::from_fn(width, height, |x, y| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = (seed % 24) as f32 - 12.0;
        let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
        let sky = 200.0 - 120.0 * fy;
        let hills = 60.0 * (fx * 9.0).sin() * (fy * 5.0).cos();
        let edge = if (x / 37 + y / 23) % 5 == 0 {
            50.0
        } else {
            0.0
        };
        let c = |base: f32| (base + hills + edge + noise).clamp(0.0, 255.0) as u8;
        Rgb([c(sky * 0.6), c(sky * 0.8), c(sky)])
    })
}

pub fn decoded_photo_like(width: u32, height: u32) -> Decoded {
    Decoded {
        image: DynamicImage::ImageRgb8(photo_like(width, height)),
        icc_profile: None,
        info: ImageInfo {
            format: InputFormat::Jpeg,
            width,
            height,
            has_alpha: false,
        },
    }
}

pub fn encode_png(image: &DynamicImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A JPEG with an EXIF APP1 segment holding only the Orientation tag.
pub fn jpeg_with_orientation(width: u32, height: u32, orientation: u16) -> Vec<u8> {
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(gradient_rgb(width, height))
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    let jpeg = jpeg.into_inner();

    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01".to_vec(); // big-endian, IFD at 8, 1 entry
    tiff.extend_from_slice(&[0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1]); // Orientation, SHORT, count 1
    tiff.extend_from_slice(&orientation.to_be_bytes());
    tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // padding + no next IFD
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);

    let mut out = jpeg[..2].to_vec(); // SOI
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// Not a usable profile, but has a valid colour-space field at bytes 16..20.
pub fn fake_icc(space: &[u8; 4]) -> Vec<u8> {
    let mut icc = vec![0u8; 129]; // odd length exercises WebP chunk padding
    icc[16..20].copy_from_slice(space);
    icc[36..40].copy_from_slice(b"acsp");
    icc
}
