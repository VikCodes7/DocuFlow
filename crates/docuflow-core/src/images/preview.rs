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
    let image = &decoded.image;
    let scaled;
    let source = if image.width().max(image.height()) > PREVIEW_MAX_SIDE {
        // `thumbnail` keeps the aspect ratio and uses fast area averaging.
        scaled = Decoded {
            image: image.thumbnail(PREVIEW_MAX_SIDE, PREVIEW_MAX_SIDE),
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
    fn small_images_keep_their_size() {
        let d = decoded_photo_like(300, 200);
        let preview = decode_bytes(&preview_jpeg(&d).unwrap(), &Limits::default()).unwrap();
        assert_eq!((preview.info.width, preview.info.height), (300, 200));
    }
}
