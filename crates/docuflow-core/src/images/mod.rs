//! Image engine (doc §7).
//!
//! - [`decode_file`]: format sniffing, input limits (AD-7), EXIF orientation.
//! - [`compress_to_target`]: binary search over encoder quality, in memory,
//!   never below [`QUALITY_FLOOR`] (§6.4, §7.2).
//! - [`resize`]: exact pixel dimensions, then [`encode_original_format`].
//! - [`preview_jpeg`]: small JPEG for before/after previews.
//!
//! Metadata (EXIF, GPS, XMP, comments) is never copied to outputs. The ICC
//! colour profile is kept, because dropping it shifts colours in wide-gamut
//! photos (e.g. Display P3 from phones).
//!
//! Planned: smaller PNG output with `oxipng`.

mod compress;
mod decode;
mod encode;
mod preview;
mod resize;

use serde::{Deserialize, Serialize};
use specta::Type;

pub use compress::{
    CompressOptions, Compressed, QUALITY_CEILING, QUALITY_FLOOR, compress_to_target,
};
pub use decode::{Decoded, decode_bytes, decode_file};
pub(crate) use encode::is_opaque;
pub use encode::{Layout, Prepared, encode, max_side, prepare};
pub use preview::{PREVIEW_MAX_SIDE, preview_jpeg, preview_jpeg_sized};
pub use resize::{
    Dimensions, RESIZE_QUALITY, check_dimensions, encode_original_format, max_side_for, resize,
};

/// Formats DocuFlow can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum InputFormat {
    Jpeg,
    Png,
    Webp,
}

/// Formats DocuFlow can write when compressing to a target size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum OutputFormat {
    Jpeg,
    Webp,
}

impl InputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }
}

impl OutputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

/// What the UI shows about an image. Dimensions are as displayed, i.e. after
/// applying EXIF orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImageInfo {
    pub format: InputFormat,
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
}

#[cfg(test)]
pub(crate) mod test_support;
