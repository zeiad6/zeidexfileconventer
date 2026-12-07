//! Windows .ico writer with PNG-compressed entries (supported since Windows Vista).

use std::io::{self, Write};

/// Pixel size from a PNG's IHDR, so a directory entry can never point at a different resolution
/// than it claims.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(data[20..24].try_into().ok()?);
    Some((w, h))
}

/// `pngs` are (size in px, PNG bytes), each square. 256 px is stored as 0 per the format.
pub fn write_ico(pngs: &[(u32, Vec<u8>)], out: &mut impl Write) -> io::Result<()> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_string());
    if pngs.is_empty() {
        return Err(bad("need at least one PNG"));
    }
    for (size, data) in pngs {
        if *size == 0 || *size > 256 {
            return Err(bad("need square PNGs of 1-256 px"));
        }
        if !data.starts_with(b"\x89PNG") {
            return Err(bad("every entry must be a PNG"));
        }
        match png_size(data) {
            Some((w, h)) if w == *size && h == *size => {}
            Some((w, h)) => return Err(bad(&format!("a {size} px entry holds a {w}x{h} PNG"))),
            None => return Err(bad("the PNG header could not be read")),
        }
    }
    let count = pngs.len() as u16;
    let mut buf = Vec::new();
    buf.extend_from_slice(&[0, 0, 1, 0]);
    buf.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (size, data) in pngs {
        let dim = if *size == 256 { 0 } else { *size as u8 };
        buf.extend_from_slice(&[dim, dim, 0, 0]);
        buf.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        buf.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in pngs {
        buf.extend_from_slice(data);
    }
    out.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signature + IHDR length/type + width/height: enough for [`png_size`] and for the writer.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&width.to_be_bytes());
        v.extend_from_slice(&height.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]);
        v
    }

    #[test]
    fn directory_points_at_images() {
        let a = png(16, 16);
        let b = png(256, 256);
        let mut out = Vec::new();
        write_ico(&[(16, a.clone()), (256, b.clone())], &mut out).unwrap();
        assert_eq!(&out[..6], &[0, 0, 1, 0, 2, 0]);
        let entry = |i: usize| &out[6 + 16 * i..6 + 16 * (i + 1)];
        assert_eq!(entry(0)[0], 16);
        assert_eq!(entry(1)[0], 0, "256 px is stored as 0");
        let off = |i: usize| u32::from_le_bytes(entry(i)[12..16].try_into().unwrap()) as usize;
        assert_eq!(&out[off(0)..off(0) + a.len()], &a[..]);
        assert_eq!(&out[off(1)..], &b[..]);
        assert!(write_ico(&[(300, png(300, 300))], &mut Vec::new()).is_err());
    }

    /// The bug this guards: four directory entries claiming 16/32/48/256 px while every one of
    /// them embedded the same full-resolution picture.
    #[test]
    fn a_size_that_does_not_match_its_png_is_rejected() {
        let big = png(4000, 3000);
        for claimed in [16u32, 32, 48, 256] {
            let err = write_ico(&[(claimed, big.clone())], &mut Vec::new()).expect_err("mismatch must not ship");
            assert!(err.to_string().contains("holds a 4000x3000 PNG"), "{err}");
        }
        assert!(write_ico(&[(32, b"\x89PNG".to_vec())], &mut Vec::new()).is_err(), "truncated header");
        assert!(write_ico(&[], &mut Vec::new()).is_err(), "no entries");
    }
}
