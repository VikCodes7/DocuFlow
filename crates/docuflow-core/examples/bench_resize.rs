//! Benchmark: resize an image and save it in its own format (doc §14).
//!
//!   cargo run --release -p docuflow-core --example bench_resize -- [image] [percent]
//!
//! Without an image path, a synthetic 24 MP PNG is used. Default: 50%.

use std::time::Instant;

use docuflow_core::Limits;
use docuflow_core::images::{
    Dimensions, decode_bytes, decode_file, encode_original_format, resize,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let percent: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50.0);
    let limits = Limits::default();

    let t = Instant::now();
    let decoded = match args.first().filter(|a| !a.is_empty()) {
        Some(path) => decode_file(path.as_ref(), &limits).expect("decode"),
        None => decode_bytes(&synthetic_png(6000, 4000), &limits).expect("decode"),
    };
    let decode_time = t.elapsed();
    let (w, h) = (decoded.info.width, decoded.info.height);
    let to = Dimensions {
        width: ((f64::from(w) * percent / 100.0).round() as u32).max(1),
        height: ((f64::from(h) * percent / 100.0).round() as u32).max(1),
    };
    let format = decoded.info.format;

    let t = Instant::now();
    let resized = resize(decoded, to).expect("resize");
    let resize_time = t.elapsed();
    let t = Instant::now();
    let bytes = encode_original_format(&resized).expect("encode");
    let encode_time = t.elapsed();

    println!(
        "{w}x{h} {format:?} -> {}x{} ({percent}%)",
        to.width, to.height
    );
    println!("decode: {decode_time:.2?}");
    println!("resize: {resize_time:.2?}");
    println!(
        "encode: {encode_time:.2?} -> {:.2} MB",
        bytes.len() as f64 / 1048576.0
    );
}

fn synthetic_png(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        let n = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) % 24;
        image::Rgb([(x / 24) as u8, (y / 16) as u8, (128 + n) as u8])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
