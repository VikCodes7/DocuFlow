//! Small JPEG previews for the before/after view.
//!
//! The same function renders both sides from decoded pixels, so the two
//! previews are scaled identically and comparable.

use super::OutputFormat;
use super::decode::Decoded;
use super::encode::{encode, prepare};
use crate::error::CoreResult;

/// Long edge of a preview, in pixels. Enough for a sharp half-window view on
/// a high-DPI screen.
pub const PREVIEW_MAX_SIDE: u32 = 2048;
const PREVIEW_QUALITY: u8 = 90;

pub fn preview_jpeg(decoded: &Decoded) -> CoreResult<Vec<u8>> {
    preview_jpeg_sized(decoded, PREVIEW_MAX_SIDE)
}

/// Like [`preview_jpeg`], with a long edge of at most `max_side` pixels
/// (e.g. small thumbnails for a list).
pub fn preview_jpeg_sized(decoded: &Decoded, max_side: u32) -> CoreResult<Vec<u8>> {
    let image = &decoded.image;
    let max_side = max_side.max(1);
    let scaled;
    let source = if image.width().max(image.height()) > max_side {
        // `thumbnail` keeps the aspect ratio and uses fast area averaging.
        scaled = Decoded {
            image: image.thumbnail(max_side, max_side),
            icc_profile: decoded.icc_profile.clone(),
            info: decoded.info,
        };
        &scaled
    } else {
        decoded
    };
    let prepared = prepare(source, OutputFormat::Jpeg)?;
    encode(&prepared, OutputFormat::Jpeg, PREVIEW_QUALITY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::decode_bytes;
    use crate::images::test_support::decoded_photo_like;
    use crate::limits::Limits;

    #[test]
    fn large_images_are_scaled_down_keeping_aspect_ratio() {
        let d = decoded_photo_like(4096, 1024);
        let preview = decode_bytes(&preview_jpeg(&d).unwrap(), &Limits::default()).unwrap();
        assert_eq!((preview.info.width, preview.info.height), (2048, 512));
    }

    #[test]
    fn thumbnails_can_be_smaller() {
        let d = decoded_photo_like(1000, 500);
        let thumb =
            decode_bytes(&preview_jpeg_sized(&d, 200).unwrap(), &Limits::default()).unwrap();
        assert_eq!((thumb.info.width, thumb.info.height), (200, 100));
    }

    #[test]
    fn small_images_keep_their_size() {
        let d = decoded_photo_like(300, 200);
        let preview = decode_bytes(&preview_jpeg(&d).unwrap(), &Limits::default()).unwrap();
        assert_eq!((preview.info.width, preview.info.height), (300, 200));
    }
}
