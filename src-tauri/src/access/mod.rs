//! Allowed-path registry (AD-6).
//!
//! Tauri capabilities don't restrict the app's own Rust code, so this registry
//! is what limits DocuFlow to files the user actually chose: files picked in a
//! dialog or dropped on the window, and folders picked as output destinations.
//! Every command must pass its paths through `check_input` / `check_output_dir`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use docuflow_core::{CoreError, CoreResult};

#[derive(Debug, Default)]
pub struct AllowedPaths {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    files: HashSet<PathBuf>,
    dirs: HashSet<PathBuf>,
}

impl AllowedPaths {
    /// Registers a user-selected file. Returns its canonical path.
    pub fn allow_file(&self, path: &Path) -> CoreResult<PathBuf> {
        let canonical = canonicalize(path)?;
        if !canonical.is_file() {
            return Err(CoreError::invalid_input("not a regular file"));
        }
        self.lock().files.insert(canonical.clone());
        Ok(canonical)
    }

    /// Registers a user-selected output folder. Returns its canonical path.
    pub fn allow_dir(&self, path: &Path) -> CoreResult<PathBuf> {
        let canonical = canonicalize(path)?;
        if !canonical.is_dir() {
            return Err(CoreError::invalid_input("not a folder"));
        }
        self.lock().dirs.insert(canonical.clone());
        Ok(canonical)
    }

    /// Returns the canonical path if the file was selected by the user.
    pub fn check_input(&self, path: &Path) -> CoreResult<PathBuf> {
        let canonical = canonicalize(path).map_err(|_| CoreError::PathNotAllowed)?;
        if self.lock().files.contains(&canonical) {
            Ok(canonical)
        } else {
            Err(CoreError::PathNotAllowed)
        }
    }

    /// Returns the canonical path if the folder was selected by the user.
    pub fn check_output_dir(&self, path: &Path) -> CoreResult<PathBuf> {
        let canonical = canonicalize(path).map_err(|_| CoreError::PathNotAllowed)?;
        if self.lock().dirs.contains(&canonical) {
            Ok(canonical)
        } else {
            Err(CoreError::PathNotAllowed)
        }
    }

    /// Where an operation on `input` writes its output: the folder the user
    /// picked, or by default the folder that holds the input. `input` must
    /// already have passed [`Self::check_input`].
    ///
    /// Writing next to a user-selected file is allowed because outputs are
    /// always new files (`output::write_new_file` never overwrites).
    pub fn output_dir_for(&self, input: &Path, requested: Option<&Path>) -> CoreResult<PathBuf> {
        match requested {
            Some(dir) => self.check_output_dir(dir),
            None => {
                let input = self.check_input(input)?;
                input
                    .parent()
                    .map(Path::to_path_buf)
                    .ok_or(CoreError::PathNotAllowed)
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A poisoned lock only means another thread panicked mid-insert;
        // the sets are still valid.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `dunce` avoids `\\?\` prefixes on Windows so paths stay displayable.
fn canonicalize(path: &Path) -> CoreResult<PathBuf> {
    Ok(dunce::canonicalize(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_registered_files_are_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let picked = dir.path().join("picked.pdf");
        let other = dir.path().join("other.pdf");
        std::fs::write(&picked, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();

        let reg = AllowedPaths::default();
        reg.allow_file(&picked).unwrap();

        assert!(reg.check_input(&picked).is_ok());
        assert_eq!(reg.check_input(&other), Err(CoreError::PathNotAllowed));
    }

    #[test]
    fn path_tricks_resolve_to_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let picked = dir.path().join("picked.pdf");
        std::fs::write(&picked, b"x").unwrap();

        let reg = AllowedPaths::default();
        reg.allow_file(&picked).unwrap();

        let roundabout = dir.path().join("sub").join("..").join("picked.pdf");
        assert!(reg.check_input(&roundabout).is_ok());
    }

    #[test]
    fn files_and_dirs_are_separate() {
        let dir = tempfile::tempdir().unwrap();
        let reg = AllowedPaths::default();
        reg.allow_dir(dir.path()).unwrap();

        assert!(reg.check_output_dir(dir.path()).is_ok());
        assert_eq!(reg.check_input(dir.path()), Err(CoreError::PathNotAllowed));
        assert!(reg.allow_file(dir.path()).is_err());
    }

    #[test]
    fn output_defaults_to_the_input_folder_only_for_selected_files() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let picked = dir.path().join("photo.jpg");
        std::fs::write(&picked, b"x").unwrap();
        let reg = AllowedPaths::default();
        let picked = reg.allow_file(&picked).unwrap();

        assert_eq!(
            reg.output_dir_for(&picked, None).unwrap(),
            dunce::canonicalize(dir.path()).unwrap()
        );
        // An explicit folder must have been picked.
        assert_eq!(
            reg.output_dir_for(&picked, Some(other.path())),
            Err(CoreError::PathNotAllowed)
        );
        reg.allow_dir(other.path()).unwrap();
        assert!(reg.output_dir_for(&picked, Some(other.path())).is_ok());
        // Unselected inputs don't unlock their folder.
        let stranger = other.path().join("x.jpg");
        std::fs::write(&stranger, b"x").unwrap();
        assert_eq!(
            reg.output_dir_for(&stranger, None),
            Err(CoreError::PathNotAllowed)
        );
    }

    #[test]
    fn missing_paths_are_not_allowed() {
        let reg = AllowedPaths::default();
        let missing = Path::new("/definitely/not/here.pdf");
        assert_eq!(reg.check_input(missing), Err(CoreError::PathNotAllowed));
    }
}
