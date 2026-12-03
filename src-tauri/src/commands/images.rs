//! Image commands (doc §4.1).
//!
//! - `inspect_image`: format, dimensions and a preview for a selected image.
//! - `compress_image`: target-size compression, optionally after resizing.
//! - `resize_image`: exact pixel dimensions, saved in the original format.
//!
//! Both run as jobs (AD-4) with progress and cancellation, write safely
//! (AD-5) and are recorded in history.

use std::io::Write;
use std::path::{Path, PathBuf};

use docuflow_core::images::{
    self, CompressOptions, Dimensions, ImageInfo, InputFormat, OutputFormat, decode_bytes,
    decode_file,
};
use docuflow_core::{CoreError, CoreResult, Limits, Stage};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, async_runtime};

use crate::access::AllowedPaths;
use crate::jobs::{JobEvent, JobManager};
use crate::logging::file_ref;
use crate::output;
use crate::previews::{Previews, write_preview};
use crate::storage::{History, JobStatus, NewJob, Operation};

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImageDetails {
    pub info: ImageInfo,
    #[specta(type = Number)]
    pub size_bytes: u64,
    /// Pass to `convertFileSrc` to display. `None` if it couldn't be made.
    pub preview_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompressImageRequest {
    /// A path returned by `pickInputFiles` or the `filesDropped` event.
    pub input_path: String,
    /// A folder from `pickOutputFolder`; `null` saves next to the original.
    pub output_dir: Option<String>,
    /// Maximum output size in bytes (a whole number).
    #[specta(type = Number)]
    pub target_bytes: u64,
    pub format: OutputFormat,
    /// Resize to these dimensions first; `null` keeps the original size.
    pub resize: Option<Dimensions>,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompressImageResult {
    pub output_path: String,
    pub output_name: String,
    #[specta(type = Number)]
    pub input_bytes: u64,
    #[specta(type = Number)]
    pub output_bytes: u64,
    pub format: OutputFormat,
    /// Encoder quality that was used, 40–95.
    pub quality: u8,
    pub width: u32,
    pub height: u32,
    /// Preview of the compressed result, scaled like `inspectImage`'s.
    pub preview_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResizeImageRequest {
    /// A path returned by `pickInputFiles` or the `filesDropped` event.
    pub input_path: String,
    /// A folder from `pickOutputFolder`; `null` saves next to the original.
    pub output_dir: Option<String>,
    /// Exact output size; the UI applies the aspect ratio.
    pub size: Dimensions,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResizeImageResult {
    pub output_path: String,
    pub output_name: String,
    #[specta(type = Number)]
    pub input_bytes: u64,
    #[specta(type = Number)]
    pub output_bytes: u64,
    /// Always the original's format.
    pub format: InputFormat,
    pub width: u32,
    pub height: u32,
    pub preview_path: Option<String>,
}

/// Reads an image's details and renders its "before" preview.
#[tauri::command]
#[specta::specta]
pub async fn inspect_image(app: AppHandle, path: String) -> CoreResult<ImageDetails> {
    let input = app.state::<AllowedPaths>().check_input(Path::new(&path))?;
    let previews = app.state::<Previews>();
    let _slot = previews.slot.lock().await;
    let preview_dir = previews.dir().to_path_buf();

    async_runtime::spawn_blocking(move || {
        let size_bytes = std::fs::metadata(&input)?.len();
        let decoded = decode_file(&input, &Limits::default())?;
        Ok(ImageDetails {
            info: decoded.info,
            size_bytes,
            preview_path: make_preview(&preview_dir, &decoded),
        })
    })
    .await
    .map_err(|_| CoreError::Internal)?
}

/// Compresses one image to at most `targetBytes`. Progress and the job id
/// (for `cancelJob`) arrive on `events`.
#[tauri::command]
#[specta::specta]
pub async fn compress_image(
    app: AppHandle,
    request: CompressImageRequest,
    events: Channel<JobEvent>,
) -> CoreResult<CompressImageResult> {
    let input_path = request.input_path.clone();
    let output_dir = request.output_dir.clone();
    run_saving_job(
        &app,
        Operation::CompressImage,
        &input_path,
        output_dir.as_deref(),
        events,
        move |ctx, paths| compress_job(ctx, paths, &request),
    )
    .await
}

/// Resizes one image to exactly `size`, keeping its format.
#[tauri::command]
#[specta::specta]
pub async fn resize_image(
    app: AppHandle,
    request: ResizeImageRequest,
    events: Channel<JobEvent>,
) -> CoreResult<ResizeImageResult> {
    let size = request.size;
    run_saving_job(
        &app,
        Operation::ResizeImage,
        &request.input_path,
        request.output_dir.as_deref(),
        events,
        move |ctx, paths| resize_job(ctx, paths, size),
    )
    .await
}

/// Where a job reads from and writes to, already access-checked.
struct JobPaths {
    input: PathBuf,
    output_dir: PathBuf,
    preview_dir: PathBuf,
}

/// What every job that saves one file reports back.
trait SavedFile {
    fn output_path(&self) -> &str;
    fn sizes(&self) -> (u64, u64);
}

impl SavedFile for CompressImageResult {
    fn output_path(&self) -> &str {
        &self.output_path
    }
    fn sizes(&self) -> (u64, u64) {
        (self.input_bytes, self.output_bytes)
    }
}

impl SavedFile for ResizeImageResult {
    fn output_path(&self) -> &str {
        &self.output_path
    }
    fn sizes(&self) -> (u64, u64) {
        (self.input_bytes, self.output_bytes)
    }
}

/// Checks access, runs `job` in the job queue, then records history, lets
/// the user open the output and logs the outcome.
async fn run_saving_job<T, F>(
    app: &AppHandle,
    operation: Operation,
    input_path: &str,
    output_dir: Option<&str>,
    events: Channel<JobEvent>,
    job: F,
) -> CoreResult<T>
where
    T: SavedFile + Send + 'static,
    F: FnOnce(&docuflow_core::JobContext, &JobPaths) -> CoreResult<T> + Send + 'static,
{
    let access = app.state::<AllowedPaths>();
    let input = access.check_input(Path::new(input_path))?;
    let paths = JobPaths {
        output_dir: access.output_dir_for(&input, output_dir.map(Path::new))?,
        preview_dir: app.state::<Previews>().dir().to_path_buf(),
        input: input.clone(),
    };

    let result = app
        .state::<JobManager>()
        .run(events, move |ctx| job(ctx, &paths))
        .await;

    record_history(app, operation, file_name(&input), &result);
    match &result {
        Ok(done) => {
            // Lets the user open or reveal the output, or feed it to another tool.
            let _ = access.allow_file(Path::new(done.output_path()));
            let (input_bytes, output_bytes) = done.sizes();
            tracing::info!(
                file = %file_ref(&input),
                ?operation,
                input_bytes,
                output_bytes,
                "image saved"
            );
        }
        Err(err) => {
            tracing::info!(file = %file_ref(&input), ?operation, code = err.code(), "image job failed")
        }
    }
    result
}

fn compress_job(
    ctx: &docuflow_core::JobContext,
    paths: &JobPaths,
    request: &CompressImageRequest,
) -> CoreResult<CompressImageResult> {
    let limits = Limits::default();
    ctx.report(Stage::Reading, 0.0);
    if let Some(size) = request.resize {
        images::check_dimensions(size, images::max_side(request.format), &limits)?;
    }
    let input_bytes = std::fs::metadata(&paths.input)?.len();
    let mut decoded = decode_file(&paths.input, &limits)?;
    ctx.check_cancelled()?;
    if let Some(size) = request.resize {
        ctx.report(Stage::Processing, 5.0);
        decoded = images::resize(decoded, size)?;
        ctx.check_cancelled()?;
    }

    let compressed = images::compress_to_target(
        &decoded,
        &CompressOptions {
            format: request.format,
            target_bytes: request.target_bytes,
            input_bytes: Some(input_bytes),
        },
        ctx,
    )?;
    drop(decoded);
    ctx.check_cancelled()?;

    ctx.report(Stage::Writing, 96.0);
    let path = write_output(
        paths,
        "compressed",
        compressed.format.extension(),
        &compressed.bytes,
    )?;
    let preview_path = preview_of_output(&paths.preview_dir, &compressed.bytes);
    ctx.report(Stage::Writing, 100.0);

    Ok(CompressImageResult {
        output_name: file_name(&path),
        output_path: path.to_string_lossy().into_owned(),
        input_bytes,
        output_bytes: compressed.bytes.len() as u64,
        format: compressed.format,
        quality: compressed.quality,
        width: compressed.width,
        height: compressed.height,
        preview_path,
    })
}

fn resize_job(
    ctx: &docuflow_core::JobContext,
    paths: &JobPaths,
    size: Dimensions,
) -> CoreResult<ResizeImageResult> {
    let limits = Limits::default();
    ctx.report(Stage::Reading, 0.0);
    let input_bytes = std::fs::metadata(&paths.input)?.len();
    let decoded = decode_file(&paths.input, &limits)?;
    let format = decoded.info.format;
    images::check_dimensions(size, images::max_side_for(format), &limits)?;
    ctx.check_cancelled()?;

    ctx.report(Stage::Processing, 30.0);
    let resized = images::resize(decoded, size)?;
    ctx.check_cancelled()?;

    ctx.report(Stage::Encoding, 60.0);
    let bytes = images::encode_original_format(&resized)?;
    // The preview comes from the resized pixels: no need to decode the file.
    let preview_path = make_preview(&paths.preview_dir, &resized);
    drop(resized);
    ctx.check_cancelled()?;

    ctx.report(Stage::Writing, 95.0);
    let path = write_output(paths, "resized", format.extension(), &bytes)?;
    ctx.report(Stage::Writing, 100.0);

    Ok(ResizeImageResult {
        output_name: file_name(&path),
        output_path: path.to_string_lossy().into_owned(),
        input_bytes,
        output_bytes: bytes.len() as u64,
        format,
        width: size.width,
        height: size.height,
        preview_path,
    })
}

/// Saves `bytes` as `<stem>-<operation>.<extension>` without overwriting.
fn write_output(
    paths: &JobPaths,
    operation: &str,
    extension: &str,
    bytes: &[u8],
) -> CoreResult<PathBuf> {
    let stem = paths
        .input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_owned());
    let name = output::default_name(&stem, operation, extension);
    output::write_new_file(&paths.output_dir, &name, |file| {
        file.write_all(bytes)?;
        Ok(())
    })
}

/// Preview of a saved file, decoded back so it shows exactly what was written.
/// The file is saved by now, so this never fails the job.
fn preview_of_output(dir: &Path, bytes: &[u8]) -> Option<String> {
    decode_bytes(bytes, &Limits::default())
        .ok()
        .and_then(|out| make_preview(dir, &out))
}

/// Previews are a convenience: failures are logged, not reported.
fn make_preview(dir: &Path, decoded: &images::Decoded) -> Option<String> {
    let result = images::preview_jpeg(decoded).and_then(|jpeg| write_preview(dir, &jpeg));
    match result {
        Ok(path) => Some(path.to_string_lossy().into_owned()),
        Err(err) => {
            tracing::warn!(code = err.code(), "preview failed");
            None
        }
    }
}

fn record_history<T: SavedFile>(
    app: &AppHandle,
    operation: Operation,
    input_name: String,
    result: &CoreResult<T>,
) {
    let (status, output_paths, input_bytes, output_bytes) = match result {
        Ok(done) => {
            let (input, output) = done.sizes();
            (
                JobStatus::Succeeded,
                vec![done.output_path().to_owned()],
                Some(input),
                Some(output),
            )
        }
        Err(CoreError::Cancelled) => (JobStatus::Cancelled, Vec::new(), None, None),
        Err(_) => (JobStatus::Failed, Vec::new(), None, None),
    };
    let job = NewJob {
        operation,
        status,
        source_names: vec![input_name],
        output_paths,
        input_bytes,
        output_bytes,
    };
    // History is best-effort: never fail a finished job because of it.
    if let Err(err) = app.state::<History>().record(&job) {
        tracing::warn!(code = err.code(), "could not record history");
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use docuflow_core::{CancelToken, JobContext, Progress};

    fn photo_jpeg(dir: &Path, name: &str) -> PathBuf {
        let mut seed = 7u32;
        let img = image::RgbImage::from_fn(640, 480, |x, y| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let n = (seed >> 16) as u8 % 32;
            image::Rgb([(x % 256) as u8 ^ n, (y % 256) as u8, n.wrapping_mul(5)])
        });
        let path = dir.join(name);
        img.save_with_format(&path, image::ImageFormat::Jpeg)
            .unwrap();
        path
    }

    fn request(input: &Path, target_bytes: u64, format: OutputFormat) -> CompressImageRequest {
        CompressImageRequest {
            input_path: input.to_string_lossy().into_owned(),
            output_dir: None,
            target_bytes,
            format,
            resize: None,
        }
    }

    fn paths(input: &Path, out: &Path, previews: &Path) -> JobPaths {
        JobPaths {
            input: input.to_path_buf(),
            output_dir: out.to_path_buf(),
            preview_dir: previews.to_path_buf(),
        }
    }

    fn run(
        input: &Path,
        out: &Path,
        previews: &Path,
        req: &CompressImageRequest,
    ) -> CoreResult<CompressImageResult> {
        let noop = |_: Progress| {};
        let ctx = JobContext::new(CancelToken::new(), &noop);
        compress_job(&ctx, &paths(input, out, previews), req)
    }

    fn run_resize(input: &Path, out: &Path, size: Dimensions) -> CoreResult<ResizeImageResult> {
        let previews = tempfile::tempdir().unwrap();
        let noop = |_: Progress| {};
        let ctx = JobContext::new(CancelToken::new(), &noop);
        resize_job(&ctx, &paths(input, out, previews.path()), size)
    }

    fn size(width: u32, height: u32) -> Dimensions {
        Dimensions { width, height }
    }

    #[test]
    fn compresses_next_to_the_original_without_touching_it() {
        let dir = tempfile::tempdir().unwrap();
        let previews = tempfile::tempdir().unwrap();
        let input = photo_jpeg(dir.path(), "holiday.jpg");
        let original = std::fs::read(&input).unwrap();
        let target = original.len() as u64 / 2;

        for format in [OutputFormat::Jpeg, OutputFormat::Webp] {
            let done = run(
                &input,
                dir.path(),
                previews.path(),
                &request(&input, target, format),
            )
            .unwrap();
            assert!(done.output_bytes <= target);
            assert_eq!(
                std::fs::metadata(&done.output_path).unwrap().len(),
                done.output_bytes
            );
            assert_eq!((done.width, done.height), (640, 480));
            assert!(Path::new(done.preview_path.as_ref().unwrap()).starts_with(previews.path()));
        }
        assert_eq!(
            std::fs::read(&input).unwrap(),
            original,
            "original untouched"
        );

        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "holiday-compressed.jpg",
                "holiday-compressed.webp",
                "holiday.jpg"
            ]
        );
    }

    #[test]
    fn a_second_run_gets_a_numbered_name() {
        let dir = tempfile::tempdir().unwrap();
        let previews = tempfile::tempdir().unwrap();
        let input = photo_jpeg(dir.path(), "a.jpg");
        let req = request(&input, 10_000_000, OutputFormat::Jpeg);
        run(&input, dir.path(), previews.path(), &req).unwrap();
        let second = run(&input, dir.path(), previews.path(), &req).unwrap();
        assert_eq!(second.output_name, "a-compressed (1).jpg");
    }

    #[test]
    fn unreachable_targets_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let previews = tempfile::tempdir().unwrap();
        let input = photo_jpeg(dir.path(), "a.jpg");
        let err = run(
            &input,
            dir.path(),
            previews.path(),
            &request(&input, 500, OutputFormat::Jpeg),
        )
        .unwrap_err();
        assert_eq!(err.code(), "TargetUnreachable");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn compress_can_resize_first() {
        let dir = tempfile::tempdir().unwrap();
        let previews = tempfile::tempdir().unwrap();
        let input = photo_jpeg(dir.path(), "a.jpg");
        // Too small for 640x480 at the quality floor, fine at 160x120.
        let err = run(
            &input,
            dir.path(),
            previews.path(),
            &request(&input, 6_000, OutputFormat::Jpeg),
        )
        .unwrap_err();
        assert_eq!(err.code(), "TargetUnreachable");

        let req = CompressImageRequest {
            resize: Some(size(160, 120)),
            ..request(&input, 6_000, OutputFormat::Jpeg)
        };
        let done = run(&input, dir.path(), previews.path(), &req).unwrap();
        assert_eq!((done.width, done.height), (160, 120));
        assert!(done.output_bytes <= 6_000);
    }

    #[test]
    fn resizes_keeping_the_format_and_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let input = photo_jpeg(dir.path(), "holiday.jpg");
        let original = std::fs::read(&input).unwrap();

        let done = run_resize(&input, dir.path(), size(320, 240)).unwrap();
        assert_eq!(done.output_name, "holiday-resized.jpg");
        assert_eq!(done.format, InputFormat::Jpeg);
        let back = decode_file(Path::new(&done.output_path), &Limits::default()).unwrap();
        assert_eq!((back.info.width, back.info.height), (320, 240));
        assert_eq!(
            std::fs::read(&input).unwrap(),
            original,
            "original untouched"
        );

        // PNG stays PNG.
        let png = dir.path().join("logo.png");
        image::RgbaImage::from_pixel(40, 40, image::Rgba([1, 2, 3, 128]))
            .save(&png)
            .unwrap();
        let done = run_resize(&png, dir.path(), size(80, 80)).unwrap();
        assert_eq!(done.output_name, "logo-resized.png");
        let back = decode_file(Path::new(&done.output_path), &Limits::default()).unwrap();
        assert!(back.info.has_alpha);
    }

    #[test]
    fn resize_rejects_impossible_sizes_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let input = photo_jpeg(dir.path(), "a.jpg");
        for (bad, code) in [
            (size(0, 100), "InvalidInput"),
            (size(70_000, 10), "TooLargeForFormat"),
            (size(12_000, 12_000), "ImageTooLarge"),
        ] {
            assert_eq!(
                run_resize(&input, dir.path(), bad).unwrap_err().code(),
                code,
                "{bad:?}"
            );
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn requests_deserialize_from_camel_case_json() {
        let req: CompressImageRequest = serde_json::from_str(
            r#"{"inputPath":"/a.png","outputDir":null,"targetBytes":2097152,"format":"webp","resize":{"width":800,"height":600}}"#,
        )
        .unwrap();
        assert_eq!(req.target_bytes, 2_097_152);
        assert_eq!(req.format, OutputFormat::Webp);
        assert_eq!(req.resize, Some(size(800, 600)));

        let req: ResizeImageRequest = serde_json::from_str(
            r#"{"inputPath":"/a.png","outputDir":"/out","size":{"width":1,"height":2}}"#,
        )
        .unwrap();
        assert_eq!(req.size, size(1, 2));
    }
}
