//! Office files without Office (Space): Word (.docx) as text, with headings, lists and tables;
//! Excel (.xlsx) as a table per sheet; PowerPoint (.pptx) as each slide's text. As the Python
//! app's officeview.py: only the XML inside the file is read, no macros or links are run or
//! followed, and a part bigger than MAX_PART isn't read (zip bombs). Used when Windows has no
//! previewer for the type (Office not installed). Safe on any thread.

use std::collections::HashMap;

const MAX_PART: usize = 40 * 1024 * 1024;
const MAX_LINES: usize = 2000;

pub const OOXML: &[&str] = &["docx", "docm", "dotx", "xlsx", "xlsm", "xltx", "pptx", "pptm", "ppsx", "potx"];

/// The text to show for an Office file, and whether it's prose (Word, PowerPoint) or a table.
pub fn read(path: &str, ext: &str) -> Option<(String, bool)> {
    let ext = ext.to_ascii_lowercase();
    if !OOXML.contains(&ext.as_str()) {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let zip = Zip::open(&data)?;
    let (text, prose) = match ext.as_bytes()[0] {
        b'd' => (docx(&zip)?, true),
        b'x' => (xlsx(&zip)?, false),
        _ => (pptx(&zip)?, true),
    };
    let text: Vec<&str> = text.lines().take(MAX_LINES).collect();
    let text = text.join("\n").trim().to_string();
    (!text.is_empty()).then_some((text, prose))
}

// ----- a zip file's parts (stored or deflated)
struct Zip<'a> {
    data: &'a [u8],
    /// name → (where its local header is, compressed size, method)
    parts: HashMap<String, (usize, usize, u16)>,
}

impl<'a> Zip<'a> {
    fn open(data: &'a [u8]) -> Option<Zip<'a>> {
        let u16_at = |i: usize| Some(u16::from_le_bytes(data.get(i..i + 2)?.try_into().ok()?));
        let u32_at = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
        // the end record: within the last 64 KB
        let from = data.len().saturating_sub(65_557);
        let end = (from..data.len().saturating_sub(21)).rev().find(|&i| data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
        let count = u16_at(end + 10)? as usize;
        let mut at = u32_at(end + 16)? as usize;
        let mut parts = HashMap::new();
        for _ in 0..count {
            if u32_at(at)? != 0x0201_4b50 {
                break;
            }
            let method = u16_at(at + 10)?;
            let size = u32_at(at + 20)? as usize;
            let (n, x, c) = (u16_at(at + 28)? as usize, u16_at(at + 30)? as usize, u16_at(at + 32)? as usize);
            let local = u32_at(at + 42)? as usize;
            let name = String::from_utf8_lossy(data.get(at + 46..at + 46 + n)?).replace('\\', "/");
            parts.insert(name, (local, size, method));
            at += 46 + n + x + c;
        }
        Some(Zip { data, parts })
    }

    fn part(&self, name: &str) -> Option<String> {
        let &(local, size, method) = self.parts.get(name)?;
        let d = self.data;
        if d.get(local..local + 4)? != [0x50, 0x4b, 0x03, 0x04] {
            return None;
        }
        let n = u16::from_le_bytes(d.get(local + 26..local + 28)?.try_into().ok()?) as usize;
        let x = u16::from_le_bytes(d.get(local + 28..local + 30)?.try_into().ok()?) as usize;
        let raw = d.get(local + 30 + n + x..local + 30 + n + x + size)?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, MAX_PART).ok()?,
            _ => return None,
        };
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn names(&self) -> impl Iterator<Item = &String> {
        self.parts.keys()
    }
}

// ----- XML, just enough: tags in order, and the text between them
enum Bit<'a> {
    /// a tag's name (without its prefix) and its attributes as written; `end` for </x> and <x/>
    Tag { name: &'a str, attrs: &'a str, open: bool, end: bool },
    Text(&'a str),
}

fn bits(xml: &str) -> impl Iterator<Item = Bit<'_>> {
    let mut rest = xml;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        if let Some(r) = rest.strip_prefix('<') {
            let close = r.find('>')?;
            let inside = &r[..close];
            rest = &r[close + 1..];
            if inside.starts_with('?') || inside.starts_with('!') {
                return Some(Bit::Text(""));
            }
            let closing = inside.starts_with('/');
            let inside = inside.trim_start_matches('/');
            let selfclose = inside.ends_with('/');
            let inside = inside.trim_end_matches('/');
            let (full, attrs) = inside.split_once(char::is_whitespace).unwrap_or((inside, ""));
            let name = full.rsplit(':').next().unwrap_or(full);
            Some(Bit::Tag { name, attrs, open: !closing, end: closing || selfclose })
        } else {
            let next = rest.find('<').unwrap_or(rest.len());
            let t = &rest[..next];
            rest = &rest[next..];
            Some(Bit::Text(t))
        }
    })
}

fn unescape(t: &str) -> String {
    if !t.contains('&') {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let r = &rest[i..];
        let Some(semi) = r.find(';').filter(|&s| s < 12) else {
            out.push('&');
            rest = &r[1..];
            continue;
        };
        let ent = &r[1..semi];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&r[..=semi]),
        }
        rest = &r[semi + 1..];
    }
    out.push_str(rest);
    out
}

fn attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    // name="value", with or without a prefix (w:val, val)
    for part in attrs.split('"').collect::<Vec<_>>().chunks(2) {
        if let [k, v] = part {
            let k = k.trim().trim_end_matches('=').trim();
            if k == name || k.rsplit(':').next() == Some(name) {
                return Some(v);
            }
        }
    }
    None
}

// ----- Word
fn docx(zip: &Zip) -> Option<String> {
    let xml = zip.part("word/document.xml")?;
    let mut out = String::new();
    let (mut para, mut heading, mut list, mut in_text) = (String::new(), 0u8, false, false);
    let mut cells: Vec<String> = vec![];
    let mut depth_table = 0;
    for b in bits(&xml) {
        match b {
            Bit::Tag { name: "t", open: true, end: false, .. } => in_text = true,
            Bit::Tag { name: "t", end: true, .. } => in_text = false,
            Bit::Text(t) if in_text => para.push_str(&unescape(t)),
            Bit::Tag { name: "tab", open: true, .. } => para.push('\t'),
            Bit::Tag { name: "br", open: true, .. } => para.push('\n'),
            Bit::Tag { name: "pStyle", attrs, open: true, .. } => {
                let v = attr(attrs, "val").unwrap_or("").to_ascii_lowercase();
                if let Some(n) = v.strip_prefix("heading").and_then(|n| n.parse::<u8>().ok()) {
                    heading = n;
                } else if v == "title" {
                    heading = 1;
                } else if v.contains("list") {
                    list = true;
                }
            }
            Bit::Tag { name: "numPr", open: true, .. } => list = true,
            Bit::Tag { name: "tbl", open: true, end: false, .. } => depth_table += 1,
            Bit::Tag { name: "tbl", open: false, .. } => {
                depth_table -= 1;
                out.push('\n');
            }
            Bit::Tag { name: "tr", open: false, .. } if depth_table > 0 => {
                out.push_str(&cells.join("  |  "));
                out.push('\n');
                cells.clear();
            }
            Bit::Tag { name: "tc", open: false, .. } if depth_table > 0 => {
                cells.push(std::mem::take(&mut para).trim().replace('\n', " "));
            }
            Bit::Tag { name: "p", open: false, .. } => {
                if depth_table > 0 {
                    para.push(' ');
                    continue;
                }
                let text = std::mem::take(&mut para);
                let text = text.trim_end();
                if heading > 0 && !text.is_empty() {
                    if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    out.push_str(&text.to_uppercase());
                    out.push('\n');
                } else if list && !text.is_empty() {
                    out.push_str("  •  ");
                    out.push_str(text);
                    out.push('\n');
                } else {
                    out.push_str(text);
                    out.push('\n');
                }
                (heading, list) = (0, false);
            }
            _ => {}
        }
    }
    Some(out)
}

// ----- Excel
fn column(r: &str) -> usize {
    r.bytes().take_while(u8::is_ascii_alphabetic).fold(0, |n, c| n * 26 + (c.to_ascii_uppercase() - b'A' + 1) as usize).saturating_sub(1)
}

fn xlsx(zip: &Zip) -> Option<String> {
    let mut shared = vec![];
    if let Some(xml) = zip.part("xl/sharedStrings.xml") {
        let (mut cur, mut in_t) = (String::new(), false);
        for b in bits(&xml) {
            match b {
                Bit::Tag { name: "t", open: true, end: false, .. } => in_t = true,
                Bit::Tag { name: "t", end: true, .. } => in_t = false,
                Bit::Text(t) if in_t => cur.push_str(&unescape(t)),
                Bit::Tag { name: "si", open: false, .. } => shared.push(std::mem::take(&mut cur)),
                _ => {}
            }
        }
    }
    // the sheets' names, in the workbook's order, and their files (by the workbook's links)
    let mut targets = HashMap::new();
    if let Some(xml) = zip.part("xl/_rels/workbook.xml.rels") {
        for b in bits(&xml) {
            if let Bit::Tag { name: "Relationship", attrs, open: true, .. } = b {
                if let (Some(id), Some(t)) = (attr(attrs, "Id"), attr(attrs, "Target")) {
                    let t = t.trim_start_matches('/').trim_start_matches("xl/");
                    targets.insert(id.to_string(), format!("xl/{t}"));
                }
            }
        }
    }
    let mut sheets = vec![];
    for b in bits(&zip.part("xl/workbook.xml")?) {
        if let Bit::Tag { name: "sheet", attrs, open: true, .. } = b {
            let name = unescape(attr(attrs, "name").unwrap_or("Sheet"));
            if let Some(file) = attr(attrs, "id").and_then(|id| targets.get(id)) {
                sheets.push((name, file.clone()));
            }
        }
    }
    let mut out = String::new();
    for (name, file) in sheets {
        let Some(xml) = zip.part(&file) else { continue };
        let mut rows: Vec<Vec<String>> = vec![];
        let (mut col, mut kind, mut val, mut in_v) = (0usize, String::new(), String::new(), false);
        for b in bits(&xml) {
            match b {
                Bit::Tag { name: "row", open: true, end: false, .. } => rows.push(vec![]),
                Bit::Tag { name: "c", attrs, open: true, end, .. } => {
                    col = attr(attrs, "r").map(column).unwrap_or_else(|| rows.last().map_or(0, Vec::len));
                    kind = attr(attrs, "t").unwrap_or("").to_string();
                    val.clear();
                    if end {
                        continue;
                    }
                }
                Bit::Tag { name: "v" | "t", open: true, end: false, .. } => in_v = true,
                Bit::Tag { name: "v" | "t", end: true, .. } => in_v = false,
                Bit::Text(t) if in_v => val.push_str(&unescape(t)),
                Bit::Tag { name: "c", open: false, .. } => {
                    let text = if kind == "s" { val.trim().parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default() } else { val.clone() };
                    if let Some(row) = rows.last_mut() {
                        if col < 200 {
                            if row.len() <= col {
                                row.resize(col + 1, String::new());
                            }
                            row[col] = text.replace('\n', " ");
                        }
                    }
                }
                _ => {}
            }
            if rows.len() > MAX_LINES {
                break;
            }
        }
        rows.retain(|r| r.iter().any(|c| !c.is_empty()));
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..cols).map(|c| rows.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0).min(30)).collect();
        out.push_str(&format!("{name}\n{}\n", "─".repeat(name.chars().count().max(3))));
        for r in &rows {
            let line: Vec<String> = r
                .iter()
                .enumerate()
                .map(|(c, s)| {
                    let s: String = s.chars().take(30).collect();
                    format!("{s:<w$}", w = widths[c])
                })
                .collect();
            out.push_str(line.join("  ").trim_end());
            out.push('\n');
        }
        out.push('\n');
    }
    Some(out)
}

// ----- PowerPoint
fn pptx(zip: &Zip) -> Option<String> {
    let mut slides: Vec<(usize, &String)> = zip
        .names()
        .filter_map(|n| n.strip_prefix("ppt/slides/slide").and_then(|r| r.strip_suffix(".xml")).and_then(|i| i.parse().ok()).map(|i| (i, n)))
        .collect();
    slides.sort();
    if slides.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (i, name) in slides {
        let Some(xml) = zip.part(name) else { continue };
        out.push_str(&format!("SLIDE {i}\n"));
        let (mut para, mut in_t) = (String::new(), false);
        for b in bits(&xml) {
            match b {
                Bit::Tag { name: "t", open: true, end: false, .. } => in_t = true,
                Bit::Tag { name: "t", end: true, .. } => in_t = false,
                Bit::Text(t) if in_t => para.push_str(&unescape(t)),
                Bit::Tag { name: "br", open: true, .. } => para.push('\n'),
                Bit::Tag { name: "p", open: false, .. } => {
                    let t = std::mem::take(&mut para);
                    if !t.trim().is_empty() {
                        out.push_str(t.trim_end());
                        out.push('\n');
                    }
                }
                _ => {}
            }
        }
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_bits() {
        assert_eq!(unescape("a &amp; b &lt;c&gt; &#65;&#x42; &bogus; & x"), "a & b <c> AB &bogus; & x");
        assert_eq!(attr(r#" w:val="Heading2" r:id="rId3""#, "val"), Some("Heading2"));
        assert_eq!(attr(r#" Id="rId3""#, "id"), None);
        assert_eq!(column("AB12"), 27);
        assert_eq!(column("A1"), 0);
    }

    #[test]
    fn a_word_document() {
        let doc = r#"<?xml version="1.0"?><w:document><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Plan</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Fish &amp; </w:t></w:r><w:r><w:t>chips</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>one</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#;
        let mut parts = HashMap::new();
        let mut data = vec![];
        // a stored (not deflated) part, as a zip would hold it
        let name = b"word/document.xml";
        data.extend([0x50, 0x4b, 0x03, 0x04]);
        data.extend([0u8; 22]);
        data.extend((name.len() as u16).to_le_bytes());
        data.extend([0u8; 2]);
        data.extend(name);
        data.extend(doc.as_bytes());
        parts.insert("word/document.xml".to_string(), (0, doc.len(), 0));
        let zip = Zip { data: &data, parts };
        let text = docx(&zip).unwrap();
        assert!(text.contains("PLAN\nFish & chips\n  •  one\na  |  b\n"), "{text}");
    }
}
