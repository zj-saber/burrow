//! Folder colors, the parts that need no Windows: the colors (the Python app's, by the same
//! names, so both apps read each other's), drawing a colored folder at any size, packing the
//! sizes into an .ico, and editing desktop.ini text while keeping what else is in it.

/// name, front color: the Python app's list (foldercolor.COLORS), in its order
pub const COLORS: [(&str, u32); 10] = [
    ("Red", 0xe5484d),
    ("Orange", 0xf76b15),
    ("Yellow", 0xf5c518),
    ("Green", 0x30a46c),
    ("Teal", 0x12a594),
    ("Blue", 0x3e8ef7),
    ("Purple", 0x8e4ec6),
    ("Pink", 0xd6409f),
    ("Brown", 0xa1724e),
    ("Gray", 0x8b8d98),
];

/// The sizes put in a color's .ico (as the Python app does).
pub const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

pub const SECTION: &str = ".ShellClassInfo";
/// the folder's icon before Burrow colored it (the Python app's key)
pub const SAVED_KEY: &str = "BurrowOriginalIconResource";

pub fn index_of(name: &str) -> Option<usize> {
    COLORS.iter().position(|(n, _)| n.eq_ignore_ascii_case(name))
}

// ----- colors as Qt's lighter()/darker() make them (HSV value scaled)
fn rgb(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

fn to_hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max * 255.0 };
    (h, s, max)
}

fn from_hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let s = s / 255.0;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// QColor::lighter(f): value times f/100; past 255 the color loses saturation instead.
fn lighter(c: [f32; 3], f: f32) -> [f32; 3] {
    let (h, mut s, mut v) = to_hsv(c);
    v *= f / 100.0;
    if v > 255.0 {
        s = (s - (v - 255.0)).max(0.0);
        v = 255.0;
    }
    from_hsv(h, s, v)
}

/// QColor::darker(f): value divided by f/100.
fn darker(c: [f32; 3], f: f32) -> [f32; 3] {
    let (h, s, v) = to_hsv(c);
    from_hsv(h, s, v * 100.0 / f)
}

// ----- drawing: rounded rectangles, edges smoothed by how much of each pixel they cover
#[derive(Clone, Copy)]
struct RoundRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl RoundRect {
    /// how far (pixels) point (px, py) is outside the shape (negative inside)
    fn dist(&self, px: f32, py: f32) -> f32 {
        let cx = self.x + self.w / 2.0;
        let cy = self.y + self.h / 2.0;
        let qx = (px - cx).abs() - (self.w / 2.0 - self.r);
        let qy = (py - cy).abs() - (self.h / 2.0 - self.r);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        outside + qx.max(qy).min(0.0) - self.r
    }

    fn cover(&self, px: f32, py: f32) -> f32 {
        (0.5 - self.dist(px, py)).clamp(0.0, 1.0)
    }
}

/// `src` (straight alpha, 0..1 coverage) laid over `dst` (straight RGBA).
fn blend(dst: &mut [f32; 4], src: [f32; 3], a: f32) {
    if a <= 0.0 {
        return;
    }
    let out_a = a + dst[3] * (1.0 - a);
    for k in 0..3 {
        dst[k] = if out_a > 0.0 { (src[k] * a + dst[k] * dst[3] * (1.0 - a)) / out_a } else { 0.0 };
    }
    dst[3] = out_a;
}

/// A folder in `color` (0xRRGGBB), `size` pixels square: straight RGBA, rows from the top.
/// The same shape as the Python app's: a darker back with a tab, a front with a light
/// gradient, and a soft highlight on bigger sizes.
pub fn render(size: u32, color: u32) -> Vec<u8> {
    let c = rgb(color);
    let back = darker(c, 135.0);
    let top = lighter(c, 118.0);
    let k = size as f32 / 256.0;
    let rr = |x: f32, y: f32, w: f32, h: f32, r: f32| RoundRect { x: x * k, y: y * k, w: w * k, h: h * k, r: r * k };
    let tab = rr(16.0, 40.0, 96.0, 52.0, 14.0);
    let body = rr(16.0, 62.0, 224.0, 160.0, 16.0);
    let front = rr(16.0, 92.0, 224.0, 130.0, 16.0);
    let shine = rr(16.0, 92.0, 224.0, 10.0, 5.0);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut p = [0.0f32; 4];
            blend(&mut p, back, tab.cover(px, py).max(body.cover(px, py)));
            let t = ((py / k - 92.0) / 130.0).clamp(0.0, 1.0);
            let g = [top[0] + (c[0] - top[0]) * t, top[1] + (c[1] - top[1]) * t, top[2] + (c[2] - top[2]) * t];
            blend(&mut p, g, front.cover(px, py));
            if size >= 32 {
                blend(&mut p, [255.0, 255.0, 255.0], shine.cover(px, py) * 46.0 / 255.0);
            }
            out.extend([p[0].round() as u8, p[1].round() as u8, p[2].round() as u8, (p[3] * 255.0).round() as u8]);
        }
    }
    out
}

// ----- PNG and ICO
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

/// RGBA pixels as a PNG file.
pub fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgba.len() + size as usize);
    for row in rgba.chunks(size as usize * 4) {
        raw.push(0); // no filter
        raw.extend(row);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend(size.to_be_bytes());
    head.extend(size.to_be_bytes());
    head.extend([8, 6, 0, 0, 0]); // 8 bits, RGBA
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A color's .ico: every size in SIZES, each a PNG (as the Python app writes them).
pub fn ico(color: u32) -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = SIZES.iter().map(|&s| (s, png(s, &render(s, color)))).collect();
    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, data) in &images {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        out.extend([dim, dim, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend(data);
    }
    out
}

// ----- desktop.ini text
fn heading(line: &str) -> Option<String> {
    let s = line.trim();
    (s.starts_with('[') && s.ends_with(']') && s.len() >= 2).then(|| s[1..s.len() - 1].trim().to_lowercase())
}

fn key_of(line: &str) -> Option<String> {
    let s = line.trim();
    s.split_once('=').map(|(k, _)| k.trim().to_lowercase())
}

/// The value of `key` in `[section]`, if it's there.
pub fn get(text: &str, section: &str, key: &str) -> Option<String> {
    let mut cur = None;
    for line in text.lines() {
        if let Some(h) = heading(line) {
            cur = Some(h);
        } else if cur.as_deref() == Some(section.to_lowercase().as_str()) {
            if let Some((k, v)) = line.trim().split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// `key` in `[section]` set to `value` (None takes it away); everything else as it was.
pub fn set(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let want = section.to_lowercase();
    let (mut start, mut end, mut cur) = (None, None, None::<String>);
    for (i, line) in lines.iter().enumerate() {
        if let Some(h) = heading(line) {
            if cur.as_deref() == Some(want.as_str()) && end.is_none() {
                end = Some(i);
            }
            if h == want && start.is_none() {
                start = Some(i);
            }
            cur = Some(h);
        }
    }
    let Some(start) = start else {
        let Some(v) = value else { return text.to_string() };
        let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push(format!("[{section}]"));
        out.push(format!("{key}={v}"));
        return out.join("\r\n") + "\r\n";
    };
    let end = end.unwrap_or(lines.len());
    let mut out: Vec<String> = lines[..=start].iter().map(|l| l.to_string()).collect();
    let mut found = false;
    for line in &lines[start + 1..end] {
        if key_of(line).is_some_and(|k| k == key.to_lowercase()) {
            found = true;
            if let Some(v) = value {
                out.push(format!("{key}={v}"));
            }
            continue;
        }
        out.push(line.to_string());
    }
    if !found {
        if let Some(v) = value {
            out.push(format!("{key}={v}"));
        }
    }
    out.extend(lines[end..].iter().map(|l| l.to_string()));
    out.join("\r\n") + "\r\n"
}

/// Anything left besides headings and comments?
pub fn has_content(text: &str) -> bool {
    text.lines().any(|l| {
        let s = l.trim();
        !s.is_empty() && heading(s).is_none() && !s.starts_with(';')
    })
}

/// The color Burrow set (by its icon in `ours`, the icons folder), from desktop.ini's text.
pub fn color_in(text: &str, ours: &str) -> Option<usize> {
    let val = get(text, SECTION, "IconResource")?;
    let val = val.trim_matches('"');
    if !val.to_lowercase().starts_with(&ours.to_lowercase()) {
        return None;
    }
    let file = val.split(',').next()?;
    let name = file.rsplit(['\\', '/']).next()?;
    index_of(name.strip_suffix(".ico").or(name.strip_suffix(".ICO")).unwrap_or(name))
}

/// desktop.ini's new text for `color` (an index in COLORS, or None: the folder's own icon
/// back). `icon` is the color's .ico path; `ours` the icons folder.
pub fn recolor(text: &str, color: Option<&str>, ours: &str) -> String {
    let ours = ours.to_lowercase();
    let current = get(text, SECTION, "IconResource");
    let mut text = text.to_string();
    match color {
        Some(icon) => {
            // the folder's own icon is remembered once, so Default can bring it back
            if let Some(cur) = current.as_deref() {
                if !cur.to_lowercase().starts_with(&ours) && get(&text, SECTION, SAVED_KEY).is_none() {
                    text = set(&text, SECTION, SAVED_KEY, Some(cur));
                }
            }
            text = set(&text, SECTION, "IconResource", Some(&format!("{icon},0")));
            // older tools (FolderPainter) use IconFile/IconIndex: they go, so ours wins
            for k in ["IconFile", "IconIndex"] {
                text = set(&text, SECTION, k, None);
            }
        }
        None => {
            let saved = get(&text, SECTION, SAVED_KEY);
            let ours_now = current.as_deref().is_some_and(|c| c.to_lowercase().starts_with(&ours));
            text = set(&text, SECTION, "IconResource", saved.as_deref());
            if !ours_now {
                // a color from another tool goes too
                for k in ["IconFile", "IconIndex"] {
                    text = set(&text, SECTION, k, None);
                }
            }
            text = set(&text, SECTION, SAVED_KEY, None);
        }
    }
    text
}

/// desktop.ini's bytes as text (UTF-16 with its mark, UTF-8, or the old code page).
pub fn decode(data: &[u8]) -> String {
    if let Some(rest) = data.strip_prefix(&[0xff, 0xfe]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    if let Some(rest) = data.strip_prefix(&[0xfe, 0xff]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(s) => s.to_string(),
        Err(_) => data.iter().map(|&b| b as char).collect(), // Latin-1, near enough for the ANSI page
    }
}

/// Text as desktop.ini is written: UTF-16 with its mark (as the Python app writes it).
pub fn encode(text: &str) -> Vec<u8> {
    let mut out = vec![0xff, 0xfe];
    for u in text.encode_utf16() {
        out.extend(u.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = r"C:\Users\z\AppData\Local\Burrow\FolderIcons";

    #[test]
    fn colors_like_qt() {
        // QColor("#3e8ef7").darker(135) and .lighter(118), as the Python app draws them
        let d = darker(rgb(0x3e8ef7), 135.0);
        let l = lighter(rgb(0x3e8ef7), 118.0);
        assert!((d[2] - 183.0).abs() < 1.5 && (d[0] - 46.0).abs() < 1.5, "{d:?}");
        assert!((l[2] - 255.0).abs() < 0.5 && l[0] > 62.0, "{l:?}");
    }

    #[test]
    fn folder_shape() {
        let px = render(32, 0xe5484d);
        assert_eq!(px.len(), 32 * 32 * 4);
        let at = |x: usize, y: usize| &px[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(at(0, 0)[3], 0); // a corner stays clear
        assert_eq!(at(16, 22)[3], 255); // the front is solid
        assert!(at(16, 22)[0] > 200); // ...and red
    }

    #[test]
    fn ico_holds_every_size() {
        let ico = ico(0x30a46c);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 10, 0]);
        let first = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
        assert_eq!(&ico[first..first + 8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
    }

    #[test]
    fn ini_keeps_other_lines() {
        let text = "[.ShellClassInfo]\r\nLocalizedResourceName=@%SystemRoot%\\x.dll,-21798\r\nIconResource=%SystemRoot%\\imageres.dll,-184\r\n[ViewState]\r\nMode=\r\n";
        let icon = format!(r"{OURS}\red.ico");
        let red = recolor(text, Some(&icon), OURS);
        assert_eq!(get(&red, SECTION, "IconResource").unwrap(), format!("{icon},0"));
        assert_eq!(get(&red, SECTION, SAVED_KEY).unwrap(), r"%SystemRoot%\imageres.dll,-184");
        assert!(red.contains("LocalizedResourceName") && red.contains("[ViewState]"));
        assert_eq!(color_in(&red, OURS), Some(0));
        // another color keeps the first saved icon
        let blue = recolor(&red, Some(&format!(r"{OURS}\blue.ico")), OURS);
        assert_eq!(color_in(&blue, OURS), Some(5));
        assert_eq!(get(&blue, SECTION, SAVED_KEY).unwrap(), r"%SystemRoot%\imageres.dll,-184");
        // Default: the folder's own icon is back, and our key gone
        let back = recolor(&blue, None, OURS);
        assert_eq!(get(&back, SECTION, "IconResource").unwrap(), r"%SystemRoot%\imageres.dll,-184");
        assert!(get(&back, SECTION, SAVED_KEY).is_none());
        assert_eq!(color_in(&back, OURS), None);
    }

    #[test]
    fn ini_from_nothing_and_back() {
        let icon = format!(r"{OURS}\teal.ico");
        let t = recolor("", Some(&icon), OURS);
        assert_eq!(t, format!("[.ShellClassInfo]\r\nIconResource={icon},0\r\n"));
        let back = recolor(&t, None, OURS);
        assert!(!has_content(&back));
        // FolderPainter's keys go when ours is set
        let fp = "[.ShellClassInfo]\r\nIconFile=C:\\fp\\x.ico\r\nIconIndex=0\r\n";
        let t = recolor(fp, Some(&icon), OURS);
        assert!(get(&t, SECTION, "IconFile").is_none() && get(&t, SECTION, "IconIndex").is_none());
    }

    #[test]
    fn ini_text_round_trip() {
        let t = "[.ShellClassInfo]\r\nIconResource=C:\\é.ico,0\r\n";
        assert_eq!(decode(&encode(t)), t);
        assert_eq!(decode(b"\xef\xbb\xbf[a]\r\n"), "[a]\r\n");
    }
}
