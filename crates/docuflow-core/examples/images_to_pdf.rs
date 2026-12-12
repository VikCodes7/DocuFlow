//! Build a PDF from images, for manual checks and timing (doc §14).
//!
//!   cargo run --release -p docuflow-core --example images_to_pdf -- out.pdf a.jpg b.png ...
//!   cargo run --release -p docuflow-core --example images_to_pdf -- --samples <dir>
//!
//! `--samples` writes test images to <dir> (an "arrow" photo tagged with each
//! EXIF orientation, a transparent PNG, a lossy WebP), plus one PDF per image
//! and `all.pdf`. Every page should show an upright arrow pointing up, with
//! the word-like bars along its top edge.

use std::path::{Path, PathBuf};
use std::time::Instant;

use docuflow_core::pdf::images_to_pdf;
use docuflow_core::{CancelToken, JobContext, Limits, Progress};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, dir] if flag == "--samples" => samples(Path::new(dir)),
        [out, inputs @ ..] if !inputs.is_empty() => {
            let inputs: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
            build(Path::new(out), &inputs);
        }
        _ => eprintln!("usage: images_to_pdf <out.pdf> <images...> | --samples <dir>"),
    }
}

fn build(out: &Path, inputs: &[PathBuf]) {
    let noop = |_: Progress| {};
    let ctx = JobContext::new(CancelToken::new(), &noop);
    let t = Instant::now();
    let mut file = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    let summary = images_to_pdf(inputs, &mut file, &Limits::default(), &ctx).expect("pdf");
    drop(file);
    println!(
        "{} -> {} pages ({} JPEGs kept as-is), {:.2} MB in {:.2?}",
        out.display(),
        summary.pages,
        summary.jpegs_kept,
        std::fs::metadata(out).unwrap().len() as f64 / 1048576.0,
        t.elapsed()
    );
}

/// An upright arrow (pointing up) with bars along the top: easy to see if
/// a page is rotated or mirrored.
fn arrow(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
        let head = fy < 0.45 && (fx - 0.5).abs() < (fy - 0.1).max(0.0) * 0.8;
        let shaft = (0.45..0.9).contains(&fy) && (fx - 0.5).abs() < 0.08;
        let bars = fy < 0.08 && fx < 0.4 && (x / 6) % 2 == 0;
        if head || shaft {
            Rgb([200, 30, 30])
        } else if bars {
            Rgb([20, 20, 120])
        } else {
            Rgb([240, 240, 230])
        }
    })
}

/// Stores the upright arrow so that applying `exif` makes it upright again.
fn stored_for(exif: u8) -> RgbImage {
    let upright = DynamicImage::ImageRgb8(arrow(240, 360));
    // The inverse of each EXIF transform.
    let stored = match exif {
        2 => upright.fliph(),
        3 => upright.rotate180(),
        4 => upright.flipv(),
        5 => upright.rotate90().fliph(),
        6 => upright.rotate270(),
        7 => upright.rotate270().fliph(),
        8 => upright.rotate90(),
        _ => upright,
    };
    stored.to_rgb8()
}

fn jpeg_with_exif(img: &RgbImage, exif: u8) -> Vec<u8> {
    let mut jpeg = std::io::Cursor::new(Vec::new());
    img.write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    let jpeg = jpeg.into_inner();
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01".to_vec();
    tiff.extend_from_slice(&[
        0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1, 0, exif, 0, 0, 0, 0, 0, 0,
    ]);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn samples(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let mut all = Vec::new();
    for exif in 1..=8u8 {
        let path = dir.join(format!("exif-{exif}.jpg"));
        std::fs::write(&path, jpeg_with_exif(&stored_for(exif), exif)).unwrap();
        all.push(path);
    }
    let mut logo = RgbaImage::from_pixel(240, 360, Rgba([0, 0, 0, 0]));
    for (x, y, p) in arrow(240, 360).enumerate_pixels() {
        if p.0 != [240, 240, 230] {
            logo.put_pixel(x, y, Rgba([p.0[0], p.0[1], p.0[2], 255]));
        }
    }
    let png = dir.join("transparent.png");
    logo.save(&png).unwrap();
    all.push(png);
    let webp = dir.join("lossy.webp");
    let a = arrow(240, 360);
    std::fs::write(
        &webp,
        &*webp::Encoder::from_rgb(a.as_raw(), 240, 360).encode(80.0),
    )
    .unwrap();
    all.push(webp);

    for input in &all {
        build(&input.with_extension("pdf"), std::slice::from_ref(input));
    }
    build(&dir.join("all.pdf"), &all);
}
