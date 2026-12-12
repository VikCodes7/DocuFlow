//! PDF engine (doc §8), built on `lopdf`.
//!
//! - [`images_to_pdf`]: one page per image; JPEGs keep their original data
//!   (§4.3). See `from_images.rs` for how each format is stored.
//!
//! Planned:
//! - `merge`, `split`
//! - `organize_pages`: reorder and remove in one call (§8.1), including
//!   reference cleanup, `prune_objects()` and a fresh (non-incremental) save
//! - `compress`: Low / Medium / High presets (§4.6)
//!
//! Encrypted PDFs return `CoreError::PdfEncrypted` unless they open with an
//! empty password (§6.4).

mod from_images;
mod jpeg;

pub use from_images::{DEFAULT_DPI, MAX_PAGE_POINTS, PdfSummary, REENCODE_QUALITY, images_to_pdf};
