//! Light syntax colors for text previews (setting text_syntax_colors), as the Python app's
//! highlight.py: comments, keys, strings, numbers, booleans, [sections] and <tags>. Plain Rust
//! (no Windows): text in, Slint's styled-text markup out. Slint's StyledText reads CommonMark,
//! so every line becomes its own paragraph with every ASCII punctuation mark escaped and the
//! leading spaces made non-breaking (nothing in a file can turn into a list, a heading or a
//! code block), and colors are <font color> tags.

use std::ops::Range;

/// What a piece of a line is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Key,
    Str,
    Num,
    Tag,
    Comment,
    Section,
    /// archive listings: a folder, and the quieter parts (sizes, totals)
    Folder,
    Dim,
}

pub type Spans = Vec<(Range<usize>, Paint)>;

/// Colors as the Python app's (light, dark).
fn color(p: Paint, dark: bool) -> &'static str {
    match (p, dark) {
        (Paint::Key, false) => "#1f5fbf",
        (Paint::Key, true) => "#7cb7ff",
        (Paint::Str, false) => "#2e7d32",
        (Paint::Str, true) => "#9ece6a",
        (Paint::Num, false) => "#b5541c",
        (Paint::Num, true) => "#e0a46e",
        (Paint::Tag, false) => "#7b3fb5",
        (Paint::Tag, true) => "#c792ea",
        (Paint::Comment | Paint::Dim, false) => "#7a7f87",
        (Paint::Comment | Paint::Dim, true) => "#8b9099",
        (Paint::Section | Paint::Folder, false) => "#a15c00",
        (Paint::Section | Paint::Folder, true) => "#f0b45a",
    }
}

/// Lines past this are left plain (they're past what the previews show anyway), as are very
/// long lines (minified files): the colors stay cheap.
const MAX_LINES: usize = 400;
const LONG_LINE: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Keys {
    None,
    Yaml,
    Json,
    /// ini, inf: `name =`; cfg, conf: `name =` or `name:`
    Ini(bool),
    Toml,
    Properties,
    Env,
    Reg,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lang {
    comments: &'static [&'static str],
    keys: Keys,
    sections: bool,
    tags: bool,
}

/// The file kinds that get colors (by extension); None: shown plain.
pub fn lang(ext: &str) -> Option<Lang> {
    let ext = ext.to_ascii_lowercase();
    let l = |comments, keys, sections| Lang { comments, keys, sections, tags: false };
    Some(match ext.as_str() {
        "yaml" | "yml" => l(&["#"], Keys::Yaml, false),
        "json" | "geojson" | "webmanifest" => l(&[], Keys::Json, false),
        "jsonc" | "json5" => l(&["//"], Keys::Json, false),
        "ini" => l(&[";", "#"], Keys::Ini(false), true),
        "inf" => l(&[";"], Keys::Ini(false), true),
        "cfg" => l(&[";", "#"], Keys::Ini(true), true),
        "conf" => l(&["#", ";"], Keys::Ini(true), true),
        "toml" => l(&["#"], Keys::Toml, true),
        "properties" => l(&["#", "!"], Keys::Properties, false),
        "env" => l(&["#"], Keys::Env, false),
        "reg" => l(&[";"], Keys::Reg, true),
        "py" | "pyw" | "sh" | "bash" | "zsh" | "ps1" | "psm1" | "rb" | "r" | "pl" | "nim" | "cmake" | "dockerfile" => l(&["#"], Keys::None, false),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "cs" | "java" | "go" | "rs" | "swift" | "kt"
        | "kts" | "dart" | "php" | "scss" | "less" | "zig" | "scala" | "groovy" | "gradle" | "slint" | "qml" | "glsl" | "hlsl" | "fx" => {
            l(&["//"], Keys::None, false)
        }
        "css" => l(&[], Keys::None, false),
        "lua" | "sql" | "hs" => l(&["--"], Keys::None, false),
        "bat" | "cmd" => l(&["rem "], Keys::None, false),
        "xml" | "html" | "htm" | "xhtml" | "svg" | "xaml" | "plist" | "vue" | "svelte" | "csproj" | "vcxproj" | "props" | "targets" | "resx" | "config"
        | "manifest" | "nuspec" | "wxs" => Lang { comments: &[], keys: Keys::None, sections: false, tags: true },
        _ => return None,
    })
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where a quoted string ends (the closing quote's byte index), backslash escapes skipped.
fn string_end(b: &[u8], start: usize) -> Option<usize> {
    let q = b[start];
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == q => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// Strings, then numbers and true/false/null... outside them.
fn strings_numbers(line: &str, out: &mut Spans) {
    let b = line.as_bytes();
    let mut i = 0;
    let mut prev: Option<char> = None;
    while i < b.len() {
        let c = line[i..].chars().next().unwrap_or(' ');
        if (c == '"' || c == '\'') && let Some(end) = string_end(b, i) {
            out.push((i..end + 1, Paint::Str));
            prev = Some(c);
            i = end + 1;
            continue;
        }
        let after_word = prev.is_some_and(|p| word(p) || p == '.');
        if !after_word && (c.is_ascii_digit() || (c == '-' && b.get(i + 1).is_some_and(u8::is_ascii_digit))) {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
                j += 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
            }
            if j < b.len() && (b[j] == b'e' || b[j] == b'E') {
                let mut k = j + 1;
                if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
                    k += 1;
                }
                if k < b.len() && b[k].is_ascii_digit() {
                    while k < b.len() && b[k].is_ascii_digit() {
                        k += 1;
                    }
                    j = k;
                }
            }
            let next = line[j..].chars().next();
            if !next.is_some_and(|n| word(n) || n == '.') {
                out.push((i..j, Paint::Num));
            }
            prev = line[..j].chars().next_back();
            i = j;
            continue;
        }
        if word(c) && !prev.is_some_and(word) {
            let mut j = i;
            while let Some(n) = line[j..].chars().next().filter(|&n| word(n)) {
                j += n.len_utf8();
            }
            if matches!(&line[i..j], "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "True" | "False" | "None") {
                out.push((i..j, Paint::Num));
            }
            prev = line[..j].chars().next_back();
            i = j;
            continue;
        }
        prev = Some(c);
        i += c.len_utf8();
    }
}

/// `<name`, `</name`, `>` and `/>`.
fn tags(line: &str, out: &mut Spans) {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            let mut j = i + 1;
            if j < b.len() && b[j] == b'/' {
                j += 1;
            }
            let name = j;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'_' | b':' | b'.' | b'-') || b[j] >= 0x80) {
                j += 1;
            }
            if j > name {
                out.push((i..j, Paint::Tag));
                i = j;
                continue;
            }
        } else if b[i] == b'>' {
            out.push((i..i + 1, Paint::Tag));
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'>') {
            out.push((i..i + 2, Paint::Tag));
            i += 2;
            continue;
        }
        i += 1;
    }
}

/// The key at the start of a config line (the part before `=` or `:`).
fn key(line: &str, keys: Keys) -> Option<Range<usize>> {
    let start = line.len() - line.trim_start().len();
    let rest = &line[start..];
    // the key ends where one of `seps` starts; every character before must pass `ok`
    let before = |from: usize, seps: &[char], ok: &dyn Fn(char) -> bool, space_after: bool| -> Option<Range<usize>> {
        let s = &line[from..];
        for (i, c) in s.char_indices() {
            if seps.contains(&c) {
                if space_after && !s[i + 1..].chars().next().is_none_or(char::is_whitespace) {
                    return None;
                }
                let k = s[..i].trim_end();
                return (!k.is_empty()).then(|| from..from + k.len());
            }
            if !ok(c) {
                return None;
            }
        }
        None
    };
    match keys {
        Keys::None => None,
        Keys::Yaml => {
            let from = if rest.starts_with("- ") { start + 2 } else { start };
            before(from, &[':'], &|c| word(c) || matches!(c, '.' | '-' | '"' | '\'' | ' ' | '/'), true)
        }
        Keys::Ini(colon) => {
            let seps: &[char] = if colon { &['=', ':'] } else { &['='] };
            before(start, seps, &|c| !matches!(c, ';' | '#' | '[' | ']'), false)
        }
        Keys::Toml => before(start, &['='], &|c| word(c) || matches!(c, '.' | '-' | '"' | '\'' | ' ' | '\t'), false),
        Keys::Properties => before(start, &['=', ':'], &|c| !matches!(c, '#' | '!'), false).filter(|r| !line[r.clone()].contains(char::is_whitespace)),
        Keys::Env => {
            let from = if rest.starts_with("export ") { start + 7 } else { start };
            let s = &line[from..];
            let end = s.find('=')?;
            let k = &s[..end];
            (!k.is_empty() && !k.starts_with(|c: char| c.is_ascii_digit()) && k.chars().all(word)).then(|| from..from + end)
        }
        Keys::Reg => {
            if rest.starts_with('@') {
                return rest[1..].starts_with('=').then(|| start..start + 1);
            }
            if !rest.starts_with('"') {
                return None;
            }
            let end = rest[1..].find('"')? + 2;
            rest[end..].starts_with('=').then(|| start..start + end)
        }
        Keys::Json => None, // strings followed by ':' (below)
    }
}

/// Where the line's comment starts, if it has one (not inside quotes; `#` only at the start
/// or after a space, so `a#b` and colors like #fff stay).
fn comment(line: &str, marks: &[&str]) -> Option<usize> {
    for mark in marks {
        if mark.ends_with(' ') {
            // "rem " in batch files: only at the start
            let t = line.trim_start();
            if t.len() >= mark.len() && t[..mark.len()].eq_ignore_ascii_case(mark) || t.eq_ignore_ascii_case(mark.trim()) {
                return Some(line.len() - t.len());
            }
            continue;
        }
        let mut from = 0;
        while let Some(i) = line[from..].find(mark).map(|i| i + from) {
            let before = &line[..i];
            let quoted = before.matches('"').count() % 2 == 1 || before.matches('\'').count() % 2 == 1;
            if !quoted && (*mark != "#" || i == 0 || before.ends_with([' ', '\t'])) {
                return Some(i);
            }
            from = i + mark.len();
        }
    }
    None
}

/// The colored pieces of one line, later ones over earlier ones.
pub fn spans(line: &str, lang: &Lang) -> Spans {
    let mut out = Spans::new();
    if line.len() > LONG_LINE {
        return out;
    }
    strings_numbers(line, &mut out);
    if lang.tags {
        tags(line, &mut out);
    }
    if lang.keys == Keys::Json {
        let b = line.as_bytes();
        let strs: Vec<Range<usize>> = out.iter().filter(|(_, p)| *p == Paint::Str).map(|(r, _)| r.clone()).collect();
        for r in strs {
            if b[r.end - 1] == b'"' && line[r.end..].trim_start().starts_with(':') {
                out.push((r, Paint::Key));
            }
        }
    } else if let Some(r) = key(line, lang.keys) {
        out.push((r, Paint::Key));
    }
    if lang.sections {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') && t.len() > 2 {
            out.push((0..line.len(), Paint::Section));
        }
    }
    if let Some(i) = comment(line, lang.comments) {
        out.push((i..line.len(), Paint::Comment));
    }
    out
}

/// Styled-text markup for text whose lines are colored by `paint` (one line at a time).
pub fn markup(text: &str, dark: bool, paint: &dyn Fn(usize, &str) -> Spans) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for (n, raw) in text.lines().take(MAX_LINES).enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let line = expand_tabs(raw.trim_end_matches('\r'));
        // each byte's paint: the last span over it wins
        let mut at: Vec<Option<Paint>> = vec![None; line.len()];
        for (r, p) in paint(n, &line) {
            for slot in at.iter_mut().take(r.end.min(line.len())).skip(r.start) {
                *slot = Some(p);
            }
        }
        let mut leading = true;
        let mut open: Option<Paint> = None;
        for (i, c) in line.char_indices() {
            let p = at[i];
            if p != open {
                if open.is_some() {
                    out.push_str("</font>");
                }
                if let Some(p) = p {
                    out.push_str("<font color=\"");
                    out.push_str(color(p, dark));
                    out.push_str("\">");
                }
                open = p;
            }
            if c != ' ' {
                leading = false;
            }
            push_escaped(&mut out, c, leading);
        }
        if open.is_some() {
            out.push_str("</font>");
        }
        if line.trim().is_empty() {
            out.push('\u{a0}'); // an empty line would end the paragraph: keep it as a line
        }
    }
    out
}

/// Colored markup for a text file's preview, if its kind gets colors.
pub fn code(text: &str, ext: &str, dark: bool) -> Option<String> {
    let lang = lang(ext)?;
    Some(markup(text, dark, &|_, line| spans(line, &lang)))
}

fn expand_tabs(line: &str) -> String {
    if !line.contains('\t') {
        return line.to_string();
    }
    let mut s = String::with_capacity(line.len() + 8);
    let mut col = 0;
    for c in line.chars() {
        if c == '\t' {
            let n = 4 - col % 4;
            s.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            s.push(c);
            col += 1;
        }
    }
    s
}

fn push_escaped(out: &mut String, c: char, leading: bool) {
    match c {
        ' ' if leading => out.push('\u{a0}'),
        // CommonMark's markup characters: all ASCII punctuation can be escaped
        c if c.is_ascii_punctuation() => {
            out.push('\\');
            out.push(c);
        }
        // the parser's placeholder for interpolated values, and other private-use characters
        c if ('\u{e000}'..='\u{f8ff}').contains(&c) => out.push('\u{fffd}'),
        c if c.is_control() => out.push(' '),
        c => out.push(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(line: &str, ext: &str) -> Vec<(String, Paint)> {
        let mut v: Vec<(String, Paint)> = spans(line, &lang(ext).unwrap()).into_iter().map(|(r, p)| (line[r].to_string(), p)).collect();
        v.dedup();
        v
    }

    #[test]
    fn json() {
        let v = painted(r#"  "name": "Burrow", "n": 12, "ok": true"#, "json");
        assert!(v.contains(&("\"name\"".into(), Paint::Key)));
        assert!(v.contains(&("\"Burrow\"".into(), Paint::Str)));
        assert!(v.contains(&("12".into(), Paint::Num)));
        assert!(v.contains(&("true".into(), Paint::Num)));
        assert!(!v.contains(&("\"Burrow\"".into(), Paint::Key)));
    }

    #[test]
    fn yaml_ini_comments() {
        assert!(painted("  - name: x # note", "yaml").contains(&("name".into(), Paint::Key)));
        assert!(painted("  - name: x # note", "yaml").contains(&("# note".into(), Paint::Comment)));
        assert!(painted("url: http://a#b", "yaml").iter().all(|(_, p)| *p != Paint::Comment));
        assert!(painted("[General]", "ini").contains(&("[General]".into(), Paint::Section)));
        assert!(painted("Theme = dark ; why", "ini").contains(&("Theme".into(), Paint::Key)));
        assert!(painted("let a = \"//x\"; // c", "rs").contains(&("// c".into(), Paint::Comment)));
        assert!(painted("REM hello", "bat").contains(&("REM hello".into(), Paint::Comment)));
        assert!(painted("export PATH=/bin", "env").contains(&("PATH".into(), Paint::Key)));
        assert!(painted("\"Shell\"=\"x\"", "reg").contains(&("\"Shell\"".into(), Paint::Key)));
    }

    #[test]
    fn numbers() {
        let v = painted("x1 = 3.5e-2 + v2.0 - 7", "py");
        assert!(v.contains(&("3.5e-2".into(), Paint::Num)));
        assert!(v.contains(&("7".into(), Paint::Num)));
        assert!(!v.iter().any(|(s, _)| s == "1" || s == "2.0" || s == "2"));
    }

    #[test]
    fn xml_tags() {
        let v = painted(r#"<a href="x">t</a>"#, "xml");
        assert!(v.contains(&("<a".into(), Paint::Tag)));
        assert!(v.contains(&("</a".into(), Paint::Tag)));
        assert!(v.contains(&(">".into(), Paint::Tag)));
    }

    #[test]
    fn markup_escapes() {
        let m = code("# *x*\n\n    <b>&amp;", "py", false).unwrap();
        assert_eq!(m.lines().count(), 3);
        assert!(m.contains("\\#"));
        assert!(m.contains("\\*x\\*"));
        assert!(m.contains("\u{a0}\u{a0}\u{a0}\u{a0}\\<b\\>\\&amp\\;"));
        assert!(code("hello", "txt", false).is_none());
    }
}
