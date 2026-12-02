//! Benchmark: compress an image to a target size (doc §14 benchmark table).
//!
//!   cargo run --release -p docuflow-core --example bench_compress -- [image] [target-MB] [jpeg|webp]
//!
//! Without an image path, a synthetic 12 MP image is used.

use std::time::Instant;

use docuflow_core::images::{
    CompressOptions, OutputFormat, compress_to_target, decode_bytes, decode_file,
};
use docuflow_core::{CancelToken, JobContext, Limits, Progress};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let target_mb: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let format = match args.get(2).map(String::as_str) {
        Some("webp") => OutputFormat::Webp,
        _ => OutputFormat::Jpeg,
    };
    let limits = Limits::default();

    let t = Instant::now();
    let (decoded, input_bytes) = match args.first().filter(|a| !a.is_empty()) {
        Some(path) => (
            decode_file(path.as_ref(), &limits).expect("decode"),
            std::fs::metadata(path).unwrap().len(),
        ),
        None => {
            let png = synthetic_png(4032, 3024);
            (
                decode_bytes(&png, &limits).expect("decode"),
                png.len() as u64,
            )
        }
    };
    let decode_time = t.elapsed();

    let rounds = std::sync::atomic::AtomicU32::new(0);
    let sink = |p: Progress| {
        if matches!(p.stage, docuflow_core::Stage::Encoding) {
            rounds.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    };
    let ctx = JobContext::new(CancelToken::new(), &sink);
    let options = CompressOptions {
        format,
        target_bytes: (target_mb * 1024.0 * 1024.0) as u64,
        input_bytes: Some(input_bytes),
    };

    let t = Instant::now();
    let result = compress_to_target(&decoded, &options, &ctx);
    let compress_time = t.elapsed();

    println!(
        "{}x{} {:?}, input {:.2} MB, target {target_mb} MB {format:?}",
        decoded.info.width,
        decoded.info.height,
        decoded.info.format,
        input_bytes as f64 / 1048576.0
    );
    println!("decode:   {decode_time:.2?}");
    match result {
        Ok(out) => println!(
            "compress: {compress_time:.2?} -> {:.2} MB at quality {} ({} search rounds)",
            out.bytes.len() as f64 / 1048576.0,
            out.quality,
            rounds.into_inner().saturating_sub(1)
        ),
        Err(err) => println!("compress: {compress_time:.2?} -> {err:?}"),
    }
}

fn synthetic_png(width: u32, height: u32) -> Vec<u8> {
    let mut seed = 0x2545_f491_u32;
    let img = image::RgbImage::from_fn(width, height, |x, y| {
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
        let c = |b: f32| (b + hills + edge + noise).clamp(0.0, 255.0) as u8;
        image::Rgb([c(sky * 0.6), c(sky * 0.8), c(sky)])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
