//! The start of a text file, for the preview pane, Columns' preview and Space. Any file can
//! be one (logs, configs, code, files without an extension): the first 32 KB are read on a
//! thread and kept if they read as text. Not files only in the cloud (reading would download
//! them).

/// How much is read and shown.
const MAX_BYTES: usize = 32 * 1024;
const MAX_LINES: usize = 400;
const CLOUD_ONLY: u32 = 0x1000 | 0x40000 | 0x400000; // offline, recall on open / on data access

/// The file's first lines, if it's text. Touches the disk: call it on a thread.
pub fn read(path: &str) -> Option<String> {
    use std::io::Read;
    use std::os::windows::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_dir() || meta.len() == 0 || meta.file_attributes() & CLOUD_ONLY != 0 {
        return None;
    }
    let mut buf = vec![0u8; MAX_BYTES.min(meta.len() as usize)];
    let n = std::fs::File::open(path).ok()?.read(&mut buf).ok()?;
    buf.truncate(n);
    decode(&buf, n as u64 == meta.len())
}

/// Text from bytes (UTF-8, UTF-16 with its mark, else the old Windows code page), or None for
/// something that isn't text. `whole`: all of the file (else its end may be cut mid-character).
pub fn decode(b: &[u8], whole: bool) -> Option<String> {
    // formats that begin with a few readable bytes but aren't text (a PDF's streams, a
    // PostScript font, RTF…): their own preview (Windows' thumbnail or previewer) shows them
    const NOT_TEXT: [&[u8]; 4] = [b"%PDF-", b"%!PS-AdobeFont", b"{\\rtf", b"%FDF-"];
    if NOT_TEXT.iter().any(|m| b.starts_with(m)) {
        return None;
    }
    let text = if let Some(rest) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        let le = b[0] == 0xFF;
        let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    } else {
        if b.contains(&0) {
            return None; // a NUL: binary
        }
        match std::str::from_utf8(b) {
            Ok(s) => s.to_string(),
            // only the last character cut short by the 32 KB
            Err(e) if !whole && e.error_len().is_none() => String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned(),
            // not UTF-8: Windows-1252 (Latin-1 is close enough to show it), unless it's mostly
            // bytes above ASCII: compressed or binary data
            Err(_) => {
                if b.iter().filter(|&&c| c >= 0x80).count() * 4 > b.len() {
                    return None;
                }
                b.iter().map(|&c| c as char).collect()
            }
        }
    };
    // mostly control characters: binary after all
    let controls = text.chars().filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}')).count();
    if controls * 20 > text.chars().count().max(1) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for line in text.lines().take(MAX_LINES) {
        out.push_str(&line.replace('\t', "    "));
        out.push('\n');
    }
    Some(out.trim_end().to_string()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn not_text() {
        assert!(decode(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj", true).is_none());
        assert!(decode(b"{\\rtf1\\ansi hello}", true).is_none());
        let mostly_high: Vec<u8> = (0..200u32).map(|i| if i % 3 == 0 { b'a' } else { 0xC8 + (i % 20) as u8 }).collect();
        assert!(decode(&mostly_high, true).is_none());
        assert_eq!(decode(b"caf\xe9 au lait", true).as_deref(), Some("caf\u{e9} au lait"));
    }

    #[test]
    fn text_or_not() {
        assert_eq!(decode(b"hello\r\nworld\n", true).as_deref(), Some("hello\nworld"));
        assert_eq!(decode("\u{feff}héllo".as_bytes(), true).as_deref(), Some("héllo"));
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("hi there".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(decode(&utf16, true).as_deref(), Some("hi there"));
        assert_eq!(decode(b"caf\xe9", true).as_deref(), Some("café")); // Windows-1252
        assert_eq!(decode(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", true), None);
        assert_eq!(decode(&[1, 2, 3, 4, 5, 6, 7, 8, b'a'], true), None);
        assert_eq!(decode(b"a\tb", true).as_deref(), Some("a    b"));
        // the 32 KB cut through a character: the rest still shows
        assert_eq!(decode("ab\u{e9}".as_bytes()[..3].as_ref(), false).as_deref(), Some("ab"));
        let long: String = (0..1000).map(|i| format!("{i}\n")).collect();
        assert_eq!(decode(long.as_bytes(), true).unwrap().lines().count(), 400);
    }
}
