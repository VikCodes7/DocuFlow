//! Compress to a target file size (doc §4.1, §7.2).
//!
//! Finds the highest quality in [`QUALITY_FLOOR`, `QUALITY_CEILING`] whose
//! encoded size fits, encoding in memory:
//!
//! 1. **Predict** (images over [`SAMPLE_MIN_PIXELS`]): encode a mosaic of
//!    tiles taken across the image, about 1 MP, and scale its size up. This
//!    is cheap and usually within a step or two of the real answer.
//! 2. **Verify** on the full image, probing the predicted quality and its
//!    neighbours in parallel, and keep searching if the prediction was off.
//!
//! The search is exact: the result always fits, and the next quality up was
//! encoded and doesn't (unless the result is the ceiling).

use rayon::prelude::*;

use super::OutputFormat;
use super::decode::Decoded;
use super::encode::{Prepared, encode, prepare};
use crate::error::{CoreError, CoreResult};
use crate::job::{JobContext, Stage};

/// Never go below this quality without the user asking (§6.4).
pub const QUALITY_FLOOR: u8 = 40;
/// Above this, files grow a lot for no visible gain.
pub const QUALITY_CEILING: u8 = 95;

/// Smaller images are fast enough to search directly.
pub const SAMPLE_MIN_PIXELS: u64 = 3_000_000;
/// Side of a sample tile; a multiple of 16 so tiles line up with JPEG blocks.
const TILE: u32 = 128;
/// 8 x 8 tiles of 128 px: a 1 MP sample.
const TILES_PER_SIDE: u32 = 8;

/// Most parallel encodes at once.
const MAX_PARALLEL: usize = 3;
/// Memory allowed for parallel encoder state. An encode needs roughly
/// 3 bytes per pixel (DCT coefficients or YUV planes), so a 12 MP photo gets
/// 3 encodes at once and a 50 MP one gets 1.
const PARALLEL_MEMORY_BUDGET: u64 = 192 * 1024 * 1024;
const ENCODER_BYTES_PER_PIXEL: u64 = 3;

const ENCODE_START: f32 = 20.0;
const ENCODE_END: f32 = 95.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressOptions {
    pub format: OutputFormat,
    /// Maximum output size in bytes.
    pub target_bytes: u64,
    /// Size of the original file. When set, the output is also kept no
    /// larger than the original if the quality floor allows it, so a
    /// "compressed" file never comes out bigger than what went in.
    pub input_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compressed {
    pub bytes: Vec<u8>,
    pub format: OutputFormat,
    pub quality: u8,
    pub width: u32,
    pub height: u32,
}

/// Highest quality whose encoded size fits the target.
///
/// Returns `TargetUnreachable` with the size at the quality floor when even
/// that is too big, so the UI can suggest resizing or another format.
pub fn compress_to_target(
    decoded: &Decoded,
    options: &CompressOptions,
    ctx: &JobContext,
) -> CoreResult<Compressed> {
    if options.target_bytes == 0 {
        return Err(CoreError::invalid_input("target size must be above zero"));
    }
    ctx.check_cancelled()?;
    ctx.report(Stage::Processing, 10.0);
    let prepared = prepare(decoded, options.format)?;
    let format = options.format;

    let limit = match options.input_bytes {
        Some(input) if input > 0 => options.target_bytes.min(input),
        _ => options.target_bytes,
    };
    let pixels = u64::from(prepared.width) * u64::from(prepared.height);
    let parallel = parallelism(pixels);

    ctx.report(Stage::Processing, 15.0);
    let first = if pixels > SAMPLE_MIN_PIXELS {
        let predicted = predict_quality(&prepared, format, limit, ctx)?;
        neighbourhood(predicted, parallel)
    } else {
        Vec::new()
    };

    let outcome = search(
        |q| encode(&prepared, format, q),
        |len| len <= limit,
        first,
        parallel,
        ctx,
        (ENCODE_START, ENCODE_END),
    )?;

    let (quality, bytes) = match outcome {
        Outcome::Fits { quality, bytes } => (quality, bytes),
        // Nothing fits under the original's size, but the floor fits the
        // user's target: better than refusing.
        Outcome::FloorTooBig { floor } if floor.len() as u64 <= options.target_bytes => {
            (QUALITY_FLOOR, floor)
        }
        Outcome::FloorTooBig { floor } => {
            return Err(CoreError::TargetUnreachable {
                smallest_achievable_bytes: floor.len() as u64,
            });
        }
    };
    ctx.report(Stage::Encoding, ENCODE_END);
    Ok(Compressed {
        bytes,
        format,
        quality,
        width: prepared.width,
        height: prepared.height,
    })
}

fn parallelism(pixels: u64) -> usize {
    let by_memory = PARALLEL_MEMORY_BUDGET / (pixels * ENCODER_BYTES_PER_PIXEL).max(1);
    (by_memory as usize)
        .clamp(1, MAX_PARALLEL)
        .min(rayon::current_num_threads().max(1))
}

/// First probes on the full image: the prediction, then the next quality up
/// (which must fail for the answer to be exact), then the one below.
fn neighbourhood(predicted: u8, parallel: usize) -> Vec<u8> {
    let mut probes = vec![predicted];
    if predicted < QUALITY_CEILING {
        probes.push(predicted + 1);
    }
    if predicted > QUALITY_FLOOR {
        probes.push(predicted - 1);
    }
    probes.truncate(parallel.max(1));
    probes
}

/// Estimates the answer by searching on a ~1 MP mosaic of tiles spread over
/// the image, scaling each encoded size by the pixel ratio.
fn predict_quality(
    prepared: &Prepared,
    format: OutputFormat,
    limit: u64,
    ctx: &JobContext,
) -> CoreResult<u8> {
    let sample = sample_mosaic(prepared);
    let full_pixels = u64::from(prepared.width) * u64::from(prepared.height);
    let sample_pixels = u64::from(sample.width) * u64::from(sample.height);
    let scale = full_pixels as f64 / sample_pixels as f64;

    let outcome = search(
        |q| encode(&sample, format, q),
        |len| (len as f64 * scale) as u64 <= limit,
        Vec::new(),
        MAX_PARALLEL,
        ctx,
        (15.0, ENCODE_START),
    )?;
    Ok(match outcome {
        Outcome::Fits { quality, .. } => quality,
        Outcome::FloorTooBig { .. } => QUALITY_FLOOR,
    })
}

fn sample_mosaic(p: &Prepared) -> Prepared {
    let channels = match p.layout {
        super::Layout::Gray => 1,
        super::Layout::Rgb => 3,
        super::Layout::Rgba => 4,
    };
    let tile_w = TILE.min(p.width);
    let tile_h = TILE.min(p.height);
    let (width, height) = (tile_w * TILES_PER_SIDE, tile_h * TILES_PER_SIDE);
    let src_row = p.width as usize * channels;
    let tile_row = tile_w as usize * channels;

    let mut pixels = Vec::with_capacity(width as usize * height as usize * channels);
    for ty in 0..TILES_PER_SIDE {
        // Spread tile origins evenly, aligned to 16 px.
        let oy = ((p.height - tile_h) * ty / (TILES_PER_SIDE - 1)) & !15;
        for row in 0..tile_h {
            for tx in 0..TILES_PER_SIDE {
                let ox = ((p.width - tile_w) * tx / (TILES_PER_SIDE - 1)) & !15;
                let start = (oy + row) as usize * src_row + ox as usize * channels;
                pixels.extend_from_slice(&p.pixels[start..start + tile_row]);
            }
        }
    }
    Prepared {
        pixels,
        width,
        height,
        layout: p.layout,
        icc_profile: None,
    }
}

enum Outcome {
    Fits {
        quality: u8,
        bytes: Vec<u8>,
    },
    /// Even the floor is too big; its encoding is kept for the caller.
    FloorTooBig {
        floor: Vec<u8>,
    },
}

/// Exact search for the highest fitting quality, running up to `parallel`
/// encodes per round.
///
/// `first` is the first round's probes, normally a prediction and its
/// neighbours. While the answer is still on one side of every probe so far,
/// later rounds step outward from it in growing jumps (1, 2, 4, ...), since
/// a prediction is usually close. Once the answer is bracketed, the gap is
/// split evenly. Without a prediction, it's an even split from the start.
///
/// Bounds start one step outside the range (39 "fits", 96 "doesn't"), so
/// the floor and ceiling are probed like any other quality.
fn search<E, F>(
    encode: E,
    fits: F,
    first: Vec<u8>,
    parallel: usize,
    ctx: &JobContext,
    (progress_start, progress_end): (f32, f32),
) -> CoreResult<Outcome>
where
    E: Fn(u8) -> CoreResult<Vec<u8>> + Sync,
    F: Fn(u64) -> bool,
{
    let mut lo = QUALITY_FLOOR - 1; // highest known to fit
    let mut hi = QUALITY_CEILING + 1; // lowest known not to fit
    let mut best: Option<Vec<u8>> = None;
    let mut floor: Option<Vec<u8>> = None;
    let predicted = !first.is_empty();
    let mut probes = first;
    let mut round = 0;
    let mut jump: usize = 1;

    while hi - lo > 1 {
        probes.retain(|q| (lo + 1..hi).contains(q));
        if probes.is_empty() {
            let unbounded_above = hi > QUALITY_CEILING;
            let unbounded_below = lo < QUALITY_FLOOR;
            probes = match (predicted, unbounded_above, unbounded_below) {
                (true, true, false) => gallop(lo, hi, 1, &mut jump, parallel),
                (true, false, true) => gallop(hi, lo, -1, &mut jump, parallel),
                _ => evenly_spaced(lo, hi, parallel),
            };
        }
        ctx.check_cancelled()?;

        let results: Vec<(u8, CoreResult<Vec<u8>>)> = if probes.len() == 1 {
            vec![(probes[0], encode(probes[0]))]
        } else {
            probes.par_iter().map(|&q| (q, encode(q))).collect()
        };
        probes.clear();

        for (q, bytes) in results {
            let bytes = bytes?;
            if fits(bytes.len() as u64) {
                if q > lo {
                    lo = q;
                    best = Some(bytes);
                }
            } else {
                hi = hi.min(q);
                if q == QUALITY_FLOOR {
                    floor = Some(bytes);
                }
            }
        }
        // A fitting quality above a failing one means sizes weren't monotonic
        // here; trust the failure and search below it.
        if lo >= hi {
            lo = QUALITY_FLOOR - 1;
            best = None;
        }

        round += 1;
        let done = 1.0 - 0.5f32.powi(round);
        ctx.report(
            Stage::Encoding,
            progress_start + (progress_end - progress_start) * done,
        );
    }

    match best {
        Some(bytes) => Ok(Outcome::Fits { quality: lo, bytes }),
        None => floor
            .map(|floor| Outcome::FloorTooBig { floor })
            .ok_or(CoreError::Internal),
    }
}

/// Up to `n` probes stepping away from `from` towards `to` (both exclusive)
/// by `jump`, `2 * jump`, `4 * jump`, ...; `jump` is advanced for the next
/// round. A jump past the end is clamped to the last quality before `to`,
/// so there is always at least one probe while the gap is open.
fn gallop(from: u8, to: u8, direction: i32, jump: &mut usize, n: usize) -> Vec<u8> {
    let last = i32::from(to) - direction;
    let mut probes = Vec::with_capacity(n);
    for _ in 0..n.max(1) {
        let step = i32::try_from(*jump).unwrap_or(i32::MAX);
        *jump = jump.saturating_mul(2);
        let q = i32::from(from).saturating_add(direction.saturating_mul(step));
        let past_end = (q - last) * direction >= 0;
        probes.push(if past_end { last } else { q } as u8);
        if past_end {
            break;
        }
    }
    probes
}

/// `n` probes splitting the open interval (lo, hi) evenly.
fn evenly_spaced(lo: u8, hi: u8, n: usize) -> Vec<u8> {
    let gap = usize::from(hi - lo);
    let n = n.clamp(1, gap - 1);
    let mut probes: Vec<u8> = (1..=n).map(|i| lo + (gap * i / (n + 1)) as u8).collect();
    probes.dedup();
    probes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::test_support::{decoded_photo_like, noop_ctx};
    use crate::job::{CancelToken, Progress};

    fn options(format: OutputFormat, target_bytes: u64) -> CompressOptions {
        CompressOptions {
            format,
            target_bytes,
            input_bytes: None,
        }
    }

    fn size_at(decoded: &Decoded, format: OutputFormat, q: u8) -> u64 {
        encode(&prepare(decoded, format).unwrap(), format, q)
            .unwrap()
            .len() as u64
    }

    #[test]
    fn finds_the_highest_quality_that_fits() {
        let d = decoded_photo_like(320, 240);
        for format in [OutputFormat::Jpeg, OutputFormat::Webp] {
            let at_70 = size_at(&d, format, 70);
            let out = compress_to_target(&d, &options(format, at_70), &noop_ctx()).unwrap();

            assert!(
                out.bytes.len() as u64 <= at_70,
                "{format:?} exceeds the target"
            );
            assert!(out.quality >= 70, "{format:?} picked q{}", out.quality);
            if out.quality < QUALITY_CEILING {
                // One step up must not fit, or the search stopped too early.
                assert!(size_at(&d, format, out.quality + 1) > at_70, "{format:?}");
            }
        }
    }

    #[test]
    fn uses_the_ceiling_when_the_target_is_generous() {
        let d = decoded_photo_like(64, 64);
        let out =
            compress_to_target(&d, &options(OutputFormat::Jpeg, 10_000_000), &noop_ctx()).unwrap();
        assert_eq!(out.quality, QUALITY_CEILING);
    }

    #[test]
    fn reports_the_smallest_achievable_size() {
        let d = decoded_photo_like(320, 240);
        let floor = size_at(&d, OutputFormat::Jpeg, QUALITY_FLOOR);
        let err =
            compress_to_target(&d, &options(OutputFormat::Jpeg, 100), &noop_ctx()).unwrap_err();
        assert_eq!(
            err,
            CoreError::TargetUnreachable {
                smallest_achievable_bytes: floor
            }
        );
    }

    #[test]
    fn output_is_not_larger_than_the_original_when_avoidable() {
        let d = decoded_photo_like(320, 240);
        let original = size_at(&d, OutputFormat::Jpeg, 60);
        let opts = CompressOptions {
            input_bytes: Some(original),
            ..options(OutputFormat::Jpeg, 10_000_000)
        };
        let out = compress_to_target(&d, &opts, &noop_ctx()).unwrap();
        assert!(out.bytes.len() as u64 <= original);
    }

    #[test]
    fn falls_back_to_the_floor_when_only_the_target_allows_it() {
        let d = decoded_photo_like(320, 240);
        let floor = size_at(&d, OutputFormat::Jpeg, QUALITY_FLOOR);
        let opts = CompressOptions {
            input_bytes: Some(floor / 2),
            ..options(OutputFormat::Jpeg, floor * 2)
        };
        let out = compress_to_target(&d, &opts, &noop_ctx()).unwrap();
        assert_eq!(out.quality, QUALITY_FLOOR);
    }

    /// Runs `search` against a fake encoder whose size is `size(q)` bytes,
    /// returning the outcome and how many encodes it took.
    fn fake_search(
        size: impl Fn(u8) -> u64 + Sync,
        limit: u64,
        first: Vec<u8>,
        parallel: usize,
    ) -> (Outcome, usize) {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let encode = |q: u8| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(vec![0u8; size(q) as usize])
        };
        let outcome = search(
            encode,
            |len| len <= limit,
            first,
            parallel,
            &noop_ctx(),
            (0.0, 1.0),
        )
        .unwrap();
        (outcome, calls.into_inner())
    }

    #[test]
    fn search_is_exact_for_every_target_prediction_and_parallelism() {
        let size = |q: u8| u64::from(q) * 10;
        for parallel in 1..=3 {
            for limit in (QUALITY_FLOOR as u64 * 10)..=(QUALITY_CEILING as u64 * 10 + 5) {
                let expected = ((limit / 10) as u8).min(QUALITY_CEILING);
                for predicted in [
                    None,
                    Some(QUALITY_FLOOR),
                    Some(60),
                    Some(expected),
                    Some(QUALITY_CEILING),
                ] {
                    let first = predicted
                        .map(|p| neighbourhood(p, parallel))
                        .unwrap_or_default();
                    let (outcome, _) = fake_search(size, limit, first, parallel);
                    match outcome {
                        Outcome::Fits { quality, .. } => assert_eq!(
                            quality, expected,
                            "limit {limit}, predicted {predicted:?}, parallel {parallel}"
                        ),
                        Outcome::FloorTooBig { .. } => panic!("floor fits limit {limit}"),
                    }
                }
            }
        }
    }

    #[test]
    fn search_reports_floor_too_big_with_its_encoding() {
        let (outcome, _) = fake_search(|q| u64::from(q) * 10, 100, vec![70], 2);
        match outcome {
            Outcome::FloorTooBig { floor } => assert_eq!(floor.len(), 400),
            Outcome::Fits { quality, .. } => panic!("q{quality} can't fit"),
        }
    }

    #[test]
    fn a_good_prediction_needs_few_encodes() {
        let size = |q: u8| u64::from(q) * 10;
        // Exact prediction: q, q+1 (and q-1) in one round.
        let (_, calls) = fake_search(size, 700, neighbourhood(70, 3), 3);
        assert_eq!(calls, 3);
        // Off by two: one more galloping round.
        let (_, calls) = fake_search(size, 720, neighbourhood(70, 3), 3);
        assert!(calls <= 6, "{calls} encodes");
    }

    #[test]
    fn search_survives_non_monotonic_sizes() {
        // Size dips at q=80: a fit above a failure must not break the search.
        let size = |q: u8| if q == 80 { 100 } else { u64::from(q) * 10 };
        for parallel in 1..=3 {
            let (outcome, _) = fake_search(size, 650, Vec::new(), parallel);
            match outcome {
                Outcome::Fits { quality, bytes } => {
                    assert!(bytes.len() <= 650);
                    assert!(quality == 65 || quality == 80, "q{quality}");
                }
                Outcome::FloorTooBig { .. } => panic!("q40 fits"),
            }
        }
    }

    #[test]
    fn sample_mosaic_takes_aligned_tiles_from_across_the_image() {
        let d = decoded_photo_like(2000, 1600);
        let prepared = prepare(&d, OutputFormat::Jpeg).unwrap();
        let sample = sample_mosaic(&prepared);
        assert_eq!(
            (sample.width, sample.height),
            (TILE * TILES_PER_SIDE, TILE * TILES_PER_SIDE)
        );
        assert_eq!(
            sample.pixels.len(),
            (sample.width * sample.height * 3) as usize
        );
        // Top-left tile is the image's top-left corner.
        assert_eq!(&sample.pixels[..3], &prepared.pixels[..3]);
    }

    #[test]
    fn large_images_use_prediction_and_stay_exact() {
        let d = decoded_photo_like(2400, 1600); // 3.8 MP, above SAMPLE_MIN_PIXELS
        let target = size_at(&d, OutputFormat::Jpeg, 72);
        let out =
            compress_to_target(&d, &options(OutputFormat::Jpeg, target), &noop_ctx()).unwrap();
        assert!(out.bytes.len() as u64 <= target);
        assert!(out.quality >= 72);
        assert!(size_at(&d, OutputFormat::Jpeg, out.quality + 1) > target);
    }

    #[test]
    fn parallelism_follows_the_memory_budget() {
        assert_eq!(
            parallelism(12_000_000),
            MAX_PARALLEL.min(rayon::current_num_threads())
        );
        assert_eq!(parallelism(100_000_000), 1);
    }

    #[test]
    fn rejects_a_zero_target() {
        let d = decoded_photo_like(8, 8);
        let err = compress_to_target(&d, &options(OutputFormat::Jpeg, 0), &noop_ctx()).unwrap_err();
        assert_eq!(err.code(), "InvalidInput");
    }

    #[test]
    fn stops_when_cancelled() {
        let d = decoded_photo_like(64, 64);
        let token = CancelToken::new();
        token.cancel();
        let noop = |_: Progress| {};
        let ctx = JobContext::new(token, &noop);
        let err = compress_to_target(&d, &options(OutputFormat::Jpeg, 1_000), &ctx).unwrap_err();
        assert_eq!(err, CoreError::Cancelled);
    }

    #[test]
    fn progress_only_moves_forward() {
        let d = decoded_photo_like(320, 240);
        let target = size_at(&d, OutputFormat::Jpeg, 63);
        let seen = std::sync::Mutex::new(Vec::new());
        let sink = |p: Progress| seen.lock().unwrap().push(p.percent);
        let ctx = JobContext::new(CancelToken::new(), &sink);
        compress_to_target(&d, &options(OutputFormat::Jpeg, target), &ctx).unwrap();

        let seen = seen.into_inner().unwrap();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
        assert!(*seen.last().unwrap() <= ENCODE_END);
    }
}
