//! A picture's shape from its header alone (a few KB read, nothing decoded), for River: it
//! lays out every photo before any thumbnail exists. JPEG (with its EXIF turn: phone photos
//! stored sideways), PNG, GIF, BMP and WebP; anything else waits for its thumbnail.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// The file types read here.
pub fn readable(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "gif" | "bmp" | "webp")
}

/// Width / height, as it's shown (turned upright).
pub fn aspect(path: &str) -> Option<f32> {
    let (w, h) = size(path)?;
    (w > 0 && h > 0).then(|| w as f32 / h as f32)
}

pub fn size(path: &str) -> Option<(u32, u32)> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 32];
    let n = f.read(&mut head).ok()?;
    let head = &head[..n];
    let le16 = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as u32;
    let le24 = |b: &[u8], i: usize| b[i] as u32 | (b[i + 1] as u32) << 8 | (b[i + 2] as u32) << 16;
    if head.starts_with(&[0xFF, 0xD8]) {
        return jpeg(&mut f);
    }
    if n >= 24 && head.starts_with(b"\x89PNG") {
        return Some((u32::from_be_bytes(head[16..20].try_into().ok()?), u32::from_be_bytes(head[20..24].try_into().ok()?)));
    }
    if n >= 10 && head.starts_with(b"GIF8") {
        return Some((le16(head, 6), le16(head, 8)));
    }
    if n >= 26 && head.starts_with(b"BM") {
        let w = i32::from_le_bytes(head[18..22].try_into().ok()?);
        let h = i32::from_le_bytes(head[22..26].try_into().ok()?);
        return Some((w.unsigned_abs(), h.unsigned_abs()));
    }
    if n >= 30 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        return match &head[12..16] {
            b"VP8X" => Some((le24(head, 24) + 1, le24(head, 27) + 1)),
            b"VP8L" => {
                let b = u32::from_le_bytes(head[21..25].try_into().ok()?);
                Some(((b & 0x3FFF) + 1, ((b >> 14) & 0x3FFF) + 1))
            }
            b"VP8 " => Some((le16(head, 26) & 0x3FFF, le16(head, 28) & 0x3FFF)),
            _ => None,
        };
    }
    None
}

/// Walks a JPEG's segments (skipping their data) to the frame header; an EXIF turn of 90°
/// swaps the sides.
fn jpeg(f: &mut File) -> Option<(u32, u32)> {
    f.seek(SeekFrom::Start(2)).ok()?;
    let mut turned = false;
    for _ in 0..200 {
        let mut m = [0u8; 4];
        f.read_exact(&mut m).ok()?;
        if m[0] != 0xFF {
            return None;
        }
        let marker = m[1];
        let len = u16::from_be_bytes([m[2], m[3]]) as u64;
        if len < 2 {
            return None;
        }
        let sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if sof {
            let mut d = [0u8; 5];
            f.read_exact(&mut d).ok()?;
            let h = u16::from_be_bytes([d[1], d[2]]) as u32;
            let w = u16::from_be_bytes([d[3], d[4]]) as u32;
            return Some(if turned { (h, w) } else { (w, h) });
        }
        if marker == 0xE1 && len < 70_000 {
            let mut d = vec![0u8; len as usize - 2];
            f.read_exact(&mut d).ok()?;
            turned = exif_orientation(&d).is_some_and(|o| o >= 5);
            continue;
        }
        f.seek(SeekFrom::Current(len as i64 - 2)).ok()?;
    }
    None
}

/// The orientation tag (1-8) in an APP1 segment's data.
fn exif_orientation(d: &[u8]) -> Option<u16> {
    let t = d.strip_prefix(b"Exif\0\0")?;
    let le = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |i: usize| t.get(i..i + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |i: usize| t.get(i..i + 4).map(|b| if le { u32::from_le_bytes(b.try_into().unwrap()) } else { u32::from_be_bytes(b.try_into().unwrap()) });
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    (0..n.min(200)).find_map(|k| {
        let e = ifd + 2 + k * 12;
        (u16_at(e)? == 0x0112).then(|| u16_at(e + 8)).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, data: &[u8]) -> String {
        let dir = std::env::temp_dir().join("burrow-imgsize-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn shapes_from_headers() {
        // PNG 300x200
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(300u32.to_be_bytes());
        png.extend(200u32.to_be_bytes());
        png.extend([8, 6, 0, 0, 0]);
        assert_eq!(size(&write("a.png", &png)), Some((300, 200)));
        // GIF 10x40
        let mut gif = b"GIF89a".to_vec();
        gif.extend(10u16.to_le_bytes());
        gif.extend(40u16.to_le_bytes());
        gif.extend([0; 8]);
        assert_eq!(aspect(&write("a.gif", &gif)), Some(0.25));
        // JPEG 640x480 turned by EXIF (orientation 6): 480x640
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpg.extend(((exif.len() + 2) as u16).to_be_bytes());
        jpg.extend(&exif);
        jpg.extend([0xFF, 0xDB, 0, 4, 0, 0]); // a table, skipped
        jpg.extend([0xFF, 0xC0, 0, 11, 8, 0x01, 0xE0, 0x02, 0x80, 3, 0, 0, 0, 0]);
        assert_eq!(size(&write("a.jpg", &jpg)), Some((480, 640)));
        assert_eq!(size(&write("a.txt", b"hello there, not a picture")), None);
    }
}
