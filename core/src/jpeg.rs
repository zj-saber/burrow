//! JPEG thumbnails, decoded at reduced size.
//!
//! The decoder's scaled IDCT makes a 4000×3000 photo come out at 500×375 (or 1000×750…)
//! directly, skipping most of the work for pixels that would be thrown away. The EXIF
//! orientation (phone photos stored sideways) is applied. Anything this shouldn't guess at
//! is refused so the caller can ask Windows instead: CMYK and 16-bit JPEGs, colour profiles
//! other than sRGB, damaged or truncated files.

use jpeg_decoder::{Decoder, PixelFormat};

#[derive(Debug)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    /// 4 bytes a pixel: B, G, R, 255 (Qt's Format_RGB32 on little-endian)
    pub bgra: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotJpeg,
    Unsupported,
    Damaged,
    Io,
}

/// A thumbnail at least `min_side` pixels on its longer side (unless the photo is smaller),
/// upright. The caller shrinks it to the exact size.
pub fn thumbnail(path: &str, min_side: u16) -> Result<Thumb, Refused> {
    let data = std::fs::read(path).map_err(|_| Refused::Io)?;
    from_bytes(&data, min_side)
}

pub fn from_bytes(data: &[u8], min_side: u16) -> Result<Thumb, Refused> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err(Refused::NotJpeg);
    }
    let mut dec = Decoder::new(data);
    dec.read_info().map_err(|_| Refused::Damaged)?;
    let info = dec.info().ok_or(Refused::Damaged)?;
    if !matches!(info.pixel_format, PixelFormat::RGB24 | PixelFormat::L8) {
        return Err(Refused::Unsupported);
    }
    if let Some(icc) = dec.icc_profile() {
        if !is_srgb(&icc) {
            return Err(Refused::Unsupported);
        }
    }
    let orientation = dec.exif_data().map(exif_orientation).unwrap_or(1);
    let (w, h) = dec.scale(min_side, min_side).map_err(|_| Refused::Damaged)?;
    let pixels = dec.decode().map_err(|_| Refused::Damaged)?;
    let (w, h) = (w as usize, h as usize);
    let grey = info.pixel_format == PixelFormat::L8;
    let need = w * h * if grey { 1 } else { 3 };
    if pixels.len() < need {
        return Err(Refused::Damaged);
    }
    let (ow, oh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut bgra = vec![255u8; ow * oh * 4];
    for oy in 0..oh {
        for ox in 0..ow {
            // where this upright pixel comes from in the stored image
            let (x, y) = match orientation {
                2 => (w - 1 - ox, oy),
                3 => (w - 1 - ox, h - 1 - oy),
                4 => (ox, h - 1 - oy),
                5 => (oy, ox),
                6 => (oy, h - 1 - ox),
                7 => (w - 1 - oy, h - 1 - ox),
                8 => (w - 1 - oy, ox),
                _ => (ox, oy),
            };
            let o = (oy * ow + ox) * 4;
            if grey {
                let v = pixels[y * w + x];
                bgra[o..o + 3].copy_from_slice(&[v, v, v]);
            } else {
                let i = (y * w + x) * 3;
                bgra[o] = pixels[i + 2];
                bgra[o + 1] = pixels[i + 1];
                bgra[o + 2] = pixels[i];
            }
        }
    }
    Ok(Thumb { width: ow as u32, height: oh as u32, bgra })
}

/// An sRGB profile names itself so in its description (ASCII in v2 profiles, UTF-16 in v4).
fn is_srgb(icc: &[u8]) -> bool {
    let utf16: Vec<u8> = "sRGB".encode_utf16().flat_map(|c| c.to_be_bytes()).collect();
    icc.windows(4).any(|w| w == b"sRGB") || icc.windows(utf16.len()).any(|w| w == utf16.as_slice())
}

/// The Orientation tag (0x0112) from EXIF data (a TIFF block), 1 if absent or unreadable.
fn exif_orientation(tiff: &[u8]) -> u8 {
    let little = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return 1,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = tiff.get(o..o + 2)?;
        Some(if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = tiff.get(o..o + 4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Some(if little { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
    };
    let read = || -> Option<u8> {
        let ifd = u32_at(4)? as usize;
        let count = u16_at(ifd)? as usize;
        for i in 0..count.min(512) {
            let e = ifd + 2 + i * 12;
            if u16_at(e)? == 0x0112 {
                let v = u16_at(e + 8)?;
                return (1..=8).contains(&v).then_some(v as u8);
            }
        }
        None
    };
    read().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exif(little: bool, orientation: u16) -> Vec<u8> {
        let mut t = Vec::new();
        let p16 = |t: &mut Vec<u8>, v: u16| t.extend(if little { v.to_le_bytes() } else { v.to_be_bytes() });
        let p32 = |t: &mut Vec<u8>, v: u32| t.extend(if little { v.to_le_bytes() } else { v.to_be_bytes() });
        t.extend(if little { b"II" } else { b"MM" });
        p16(&mut t, 42);
        p32(&mut t, 8);
        p16(&mut t, 1);
        p16(&mut t, 0x0112);
        p16(&mut t, 3);
        p32(&mut t, 1);
        p16(&mut t, orientation);
        p16(&mut t, 0);
        p32(&mut t, 0);
        t
    }

    #[test]
    fn reads_orientation() {
        for o in 1..=8 {
            assert_eq!(exif_orientation(&exif(true, o)), o as u8);
            assert_eq!(exif_orientation(&exif(false, o)), o as u8);
        }
        assert_eq!(exif_orientation(b"junk"), 1);
        assert_eq!(exif_orientation(&exif(true, 9)), 1);
    }

    #[test]
    fn refuses_what_it_shouldnt_guess() {
        assert_eq!(from_bytes(b"\x89PNG....", 64).unwrap_err(), Refused::NotJpeg);
        assert_eq!(from_bytes(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 3], 64).unwrap_err(), Refused::Damaged);
        assert!(is_srgb(b"....desc....sRGB IEC61966-2.1"));
        assert!(!is_srgb(b"....desc....Display P3"));
    }
}
