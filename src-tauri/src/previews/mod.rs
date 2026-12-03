//! Session preview files (doc §3.4, AD-6).
//!
//! Previews are small JPEGs written to the app cache's `previews` folder, the
//! only folder the asset protocol may serve, so the WebView can show them
//! with `convertFileSrc`. The folder is emptied at every start, so previews
//! never outlive a session.

use std::io::Write;
use std::path::{Path, PathBuf};

use docuflow_core::CoreResult;
use tauri::async_runtime;

pub struct Previews {
    dir: PathBuf,
    /// One preview decode at a time: decoding a 100 MP image takes ~400 MB.
    pub slot: async_runtime::Mutex<()>,
}

impl Previews {
    /// Empties (or creates) `dir`.
    pub fn reset(dir: PathBuf) -> std::io::Result<Self> {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            slot: async_runtime::Mutex::new(()),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// Writes a JPEG preview under a random name and returns its path.
pub fn write_preview(dir: &Path, jpeg: &[u8]) -> CoreResult<PathBuf> {
    let mut file = tempfile::Builder::new()
        .prefix("preview-")
        .suffix(".jpg")
        .tempfile_in(dir)?;
    file.write_all(jpeg)?;
    let (_, path) = file.keep().map_err(|e| e.error)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_empties_the_folder_and_previews_get_unique_names() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("previews");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("stale.jpg"), b"old").unwrap();

        let previews = Previews::reset(dir.clone()).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);

        let a = write_preview(previews.dir(), b"a").unwrap();
        let b = write_preview(previews.dir(), b"b").unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with(&dir));
        assert_eq!(std::fs::read(&b).unwrap(), b"b");
    }
}
