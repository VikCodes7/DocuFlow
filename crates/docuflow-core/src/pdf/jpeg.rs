//! JPEG header inspection and metadata stripping, without decoding pixels.
//!
//! A JPEG is a series of segments (`FF xx` marker, then a big-endian length
//! that includes itself) up to the first SOS (start of scan); after that
//! comes entropy-coded data. Only the header segments are inspected or
//! rewritten here; the coded data is copied byte for byte.

/// What the header says about a JPEG.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JpegHeader {
    /// Stored size, before EXIF orientation.
    pub width: u32,
    pub height: u32,
    /// 1 (gray), 3 (YCbCr/RGB) or 4 (CMYK/YCCK).
    pub components: u8,
    /// Bits per sample; PDF readers handle 8.
    pub precision: u8,
    /// SOF marker: C0 baseline, C1 extended, C2 progressive, others are
    /// lossless or arithmetic-coded variants few PDF readers support.
    pub sof: u8,
    /// An Adobe APP14 segment is present. For 4-component JPEGs this means
    /// the CMYK values are stored inverted (Photoshop convention).
    pub adobe: bool,
    /// Pixel density from the JFIF segment, in dots per inch (x, y).
    pub dpi: Option<(f64, f64)>,
}

impl JpegHeader {
    /// Whether every common PDF reader can display this JPEG as-is
    /// (`DCTDecode`): 8-bit baseline or progressive, gray/colour/CMYK.
    pub fn embeddable(&self) -> bool {
        matches!(self.sof, 0xC0..=0xC2)
            && self.precision == 8
            && matches!(self.components, 1 | 3 | 4)
            && self.width > 0
            && self.height > 0
    }
}

const SOI: u8 = 0xD8;
const SOS: u8 = 0xDA;
const COM: u8 = 0xFE;
const APP0: u8 = 0xE0;
const APP14: u8 = 0xEE;

/// One header segment: marker and the bytes from `FF` to the segment's end.
struct Segment {
    marker: u8,
    start: usize,
    end: usize,
}

impl Segment {
    /// Payload after the 2-byte marker and 2-byte length.
    fn payload<'a>(&self, jpeg: &'a [u8]) -> &'a [u8] {
        &jpeg[(self.start + 4).min(self.end)..self.end]
    }
}

/// Header segments up to (not including) SOS, and where SOS starts.
/// `None` if the data isn't a well-formed JPEG header.
fn segments(jpeg: &[u8]) -> Option<(Vec<Segment>, usize)> {
    if jpeg.get(0..2) != Some(&[0xFF, SOI]) {
        return None;
    }
    let mut out = Vec::new();
    let mut pos = 2;
    loop {
        // Markers may be preceded by any number of 0xFF fill bytes.
        if *jpeg.get(pos)? != 0xFF {
            return None;
        }
        let start = pos;
        while *jpeg.get(pos)? == 0xFF {
            pos += 1;
        }
        let marker = *jpeg.get(pos)?;
        pos += 1;
        match marker {
            SOS => return Some((out, start)),
            // Standalone markers without a length.
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes([*jpeg.get(pos)?, *jpeg.get(pos + 1)?]));
        if len < 2 || pos + len > jpeg.len() {
            return None;
        }
        pos += len;
        out.push(Segment {
            marker,
            start,
            end: pos,
        });
    }
}

/// Reads the header. `None` for anything that isn't a parseable JPEG.
pub fn read_header(jpeg: &[u8]) -> Option<JpegHeader> {
    let (segments, _) = segments(jpeg)?;
    let mut header = JpegHeader {
        width: 0,
        height: 0,
        components: 0,
        precision: 0,
        sof: 0,
        adobe: false,
        dpi: None,
    };
    let mut found_sof = false;
    let mut found_jfif = false;
    for seg in &segments {
        let p = seg.payload(jpeg);
        match seg.marker {
            // SOF0–SOF15, except DHT (C4), JPG (C8) and DAC (CC).
            m @ 0xC0..=0xCF if !matches!(m, 0xC4 | 0xC8 | 0xCC) => {
                if p.len() < 6 || found_sof {
                    continue;
                }
                found_sof = true;
                header.sof = m;
                header.precision = p[0];
                header.height = u32::from(u16::from_be_bytes([p[1], p[2]]));
                header.width = u32::from(u16::from_be_bytes([p[3], p[4]]));
                header.components = p[5];
            }
            // JFIF must be the first segment; any later copy is ignored.
            APP0 if !found_jfif && p.len() >= 12 && p.starts_with(b"JFIF\0") => {
                found_jfif = true;
                let x = f64::from(u16::from_be_bytes([p[8], p[9]]));
                let y = f64::from(u16::from_be_bytes([p[10], p[11]]));
                header.dpi = match p[7] {
                    1 => Some((x, y)),
                    2 => Some((x * 2.54, y * 2.54)),
                    _ => None, // 0: aspect ratio only, no real density
                };
            }
            APP14 if p.starts_with(b"Adobe") => header.adobe = true,
            _ => {}
        }
    }
    found_sof.then_some(header)
}

/// Removes metadata segments, keeping everything needed to decode.
///
/// Removed: APP1 (EXIF, including GPS, and XMP), APP2–APP13 and APP15
/// (ICC, IPTC, Photoshop, maker data, …) and COM (comments). The ICC
/// profile is removed here because the PDF carries it separately.
/// Kept: APP0 (JFIF), APP14 (Adobe colour transform, needed to decode
/// colours correctly), and all tables, frame and scan data.
pub fn strip_metadata(jpeg: &[u8]) -> Option<Vec<u8>> {
    let (segments, sos) = segments(jpeg)?;
    let mut out = Vec::with_capacity(jpeg.len());
    out.extend_from_slice(&[0xFF, SOI]);
    for seg in &segments {
        let metadata = matches!(seg.marker, 0xE1..=0xED | 0xEF | COM);
        if !metadata {
            out.extend_from_slice(&jpeg[seg.start..seg.end]);
        }
    }
    out.extend_from_slice(&jpeg[sos..]);
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A real JPEG from `mozjpeg`, with extra segments spliced in after SOI.
    pub fn jpeg_with_segments(extra: &[(u8, &[u8])]) -> Vec<u8> {
        let img = crate::images::test_support::gradient_rgb(24, 16);
        let mut comp = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
        comp.set_size(24, 16);
        let mut started = comp.start_compress(Vec::new()).unwrap();
        started.write_scanlines(img.as_raw()).unwrap();
        let jpeg = started.finish().unwrap();

        let mut out = jpeg[..2].to_vec();
        for (marker, payload) in extra {
            out.extend_from_slice(&[0xFF, *marker]);
            out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
            out.extend_from_slice(payload);
        }
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    pub fn jfif(units: u8, x: u16, y: u16) -> Vec<u8> {
        let mut p = b"JFIF\0\x01\x02".to_vec();
        p.push(units);
        p.extend_from_slice(&x.to_be_bytes());
        p.extend_from_slice(&y.to_be_bytes());
        p.extend_from_slice(&[0, 0]);
        p
    }

    #[test]
    fn reads_size_components_and_density() {
        let jpeg = jpeg_with_segments(&[(APP0, &jfif(1, 300, 300))]);
        let h = read_header(&jpeg).unwrap();
        assert_eq!(
            (h.width, h.height, h.components, h.precision),
            (24, 16, 3, 8)
        );
        assert!(matches!(h.sof, 0xC0 | 0xC2));
        assert_eq!(h.dpi, Some((300.0, 300.0)));
        assert!(!h.adobe);
        assert!(h.embeddable());

        let per_cm = jpeg_with_segments(&[(APP0, &jfif(2, 100, 50))]);
        assert_eq!(read_header(&per_cm).unwrap().dpi, Some((254.0, 127.0)));
        let aspect_only = jpeg_with_segments(&[(APP0, &jfif(0, 1, 1))]);
        assert_eq!(read_header(&aspect_only).unwrap().dpi, None);
    }

    #[test]
    fn strips_exif_gps_and_comments_but_keeps_the_image() {
        let exif = b"Exif\0\0GPS 44.6488 N 63.5752 W secret-location";
        let jpeg = jpeg_with_segments(&[
            (APP0, &jfif(1, 72, 72)),
            (0xE1, exif),
            (0xED, b"Photoshop 3.0\0IPTC caption"),
            (COM, b"a private comment"),
            (APP14, b"Adobe\0\x64\0\0\0\0\x01"),
        ]);
        let stripped = strip_metadata(&jpeg).unwrap();
        let contains = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);

        for secret in [&b"secret-location"[..], b"IPTC caption", b"private comment"] {
            assert!(contains(&jpeg, secret));
            assert!(
                !contains(&stripped, secret),
                "{}",
                String::from_utf8_lossy(secret)
            );
        }
        assert!(contains(&stripped, b"JFIF") && contains(&stripped, b"Adobe"));
        // Same header, and still decodes to the same pixels.
        assert_eq!(read_header(&stripped).unwrap().width, 24);
        let a = image::load_from_memory(&jpeg).unwrap();
        let b = image::load_from_memory(&stripped).unwrap();
        assert_eq!(a.to_rgb8(), b.to_rgb8());
    }

    #[test]
    fn rejects_non_jpeg_and_truncated_headers() {
        assert!(read_header(b"\x89PNG\r\n\x1a\n").is_none());
        let jpeg = jpeg_with_segments(&[]);
        assert!(read_header(&jpeg[..20]).is_none());
        assert!(strip_metadata(&jpeg[..20]).is_none());
    }

    #[test]
    fn only_common_jpeg_kinds_are_embeddable() {
        let base = read_header(&jpeg_with_segments(&[])).unwrap();
        for (sof, ok) in [
            (0xC0, true),
            (0xC1, true),
            (0xC2, true),
            (0xC3, false),
            (0xC9, false),
        ] {
            assert_eq!(JpegHeader { sof, ..base }.embeddable(), ok, "{sof:#x}");
        }
        assert!(
            !JpegHeader {
                precision: 12,
                ..base
            }
            .embeddable()
        );
        assert!(
            !JpegHeader {
                components: 2,
                ..base
            }
            .embeddable()
        );
    }
}
