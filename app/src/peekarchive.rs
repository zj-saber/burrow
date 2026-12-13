//! What's inside an archive, for the preview pane, Columns' preview and Space (setting
//! preview_archives), as the Python app's archive.py. Nothing is extracted and a password is
//! never asked for. .zip-style files are read here (their central directory, at the end of the
//! file: a few KB however big the archive is); everything else goes through 7-Zip's or
//! NanaZip's command line when one is installed, else Windows' own tar.exe. Runs on a thread,
//! only for the archive being previewed.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};

use crate::highlight::{Paint, Spans};

/// Entries kept for the listing (totals still count every one); browsing an archive keeps more.
const LIMIT: usize = 5000;
pub const BROWSE_LIMIT: usize = 200_000;
thread_local! {
    static CAP: std::cell::Cell<usize> = const { std::cell::Cell::new(LIMIT) };
}

/// The whole listing (up to BROWSE_LIMIT entries), for browsing the archive as a folder.
pub fn read_all(path: &str) -> Option<Listing> {
    CAP.with(|c| c.set(BROWSE_LIMIT));
    let l = read(path);
    CAP.with(|c| c.set(LIMIT));
    l
}
/// Lines shown.
const MAX_LINES: usize = 400;
const ZIP_EXTS: &[&str] = &["zip", "jar", "apk", "cbz", "nupkg", "vsix", "epub", "xpi", "whl", "appx", "msix"];
const TAR_SUFFIXES: &[&str] =
    &[".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz", ".tbz2", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.lz", ".taz"];
const OTHER_EXTS: &[&str] =
    &["7z", "rar", "gz", "bz2", "xz", "zst", "lz", "lzma", "iso", "cab", "wim", "cbr", "cb7", "001", "arj", "lzh", "lha", "z", "msi"];

#[derive(Debug, Default)]
pub struct Listing {
    pub kind: String,
    /// (path inside, unpacked size, is a folder)
    pub entries: Vec<(String, u64, bool)>,
    pub files: u64,
    pub dirs: u64,
    pub size: u64,
    pub packed: Option<u64>,
    pub encrypted: bool,
    pub truncated: bool,
    pub error: String,
}

impl Listing {
    fn new(kind: &str) -> Listing {
        Listing { kind: kind.into(), ..Default::default() }
    }

    fn add(&mut self, name: &str, size: u64, is_dir: bool) {
        let name = name.replace('\\', "/");
        let name = name.trim_start_matches("./").trim_end_matches('/');
        if name.is_empty() || name == "." {
            return;
        }
        if is_dir {
            self.dirs += 1;
        } else {
            self.files += 1;
            self.size += size;
        }
        if self.entries.len() < CAP.with(|c| c.get()) {
            self.entries.push((name.to_string(), size, is_dir));
        } else {
            self.truncated = true;
        }
    }
}

/// Whether the preview lists this file's contents (by its name).
pub fn is_listed(name: &str) -> bool {
    let n = name.to_lowercase();
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    ZIP_EXTS.contains(&ext) || OTHER_EXTS.contains(&ext) || TAR_SUFFIXES.iter().any(|s| n.ends_with(s))
}

// ----- .zip: the central directory

fn u16_at(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]) as u64)
}
fn u32_at(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as u64)
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap_or([0; 8])))
}

/// Where the central directory is and how big (from the end records), or None: not a zip.
fn zip_directory<F: Read + Seek>(f: &mut F, len: u64) -> Option<(u64, u64)> {
    let tail = len.min(65_557 + 20);
    f.seek(SeekFrom::Start(len - tail)).ok()?;
    let mut b = vec![0u8; tail as usize];
    f.read_exact(&mut b).ok()?;
    let eocd = (0..b.len().saturating_sub(21)).rev().find(|&i| b[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let (mut size, mut offset) = (u32_at(&b, eocd + 12), u32_at(&b, eocd + 16));
    // zip64: the locator just before points at the bigger record
    if (size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF) && eocd >= 20 && b[eocd - 20..eocd - 16] == [0x50, 0x4b, 0x06, 0x07] {
        let at = u64_at(&b, eocd - 12);
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut r = [0u8; 56];
        f.read_exact(&mut r).ok()?;
        if r[..4] == [0x50, 0x4b, 0x06, 0x06] {
            size = u64_at(&r, 40);
            offset = u64_at(&r, 48);
        }
    }
    (offset.checked_add(size)? <= len).then_some((offset, size))
}

/// The entries of a central directory.
fn zip_entries(cd: &[u8], out: &mut Listing) {
    let mut packed = 0u64;
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == [0x50, 0x4b, 0x01, 0x02] {
        let flags = u16_at(cd, i + 8);
        let (mut csize, mut usize_) = (u32_at(cd, i + 20), u32_at(cd, i + 24));
        let (nlen, elen, clen) = (u16_at(cd, i + 28) as usize, u16_at(cd, i + 30) as usize, u16_at(cd, i + 32) as usize);
        let Some(raw) = cd.get(i + 46..i + 46 + nlen) else { break };
        // zip64 sizes, in the extra field
        if let Some(extra) = cd.get(i + 46 + nlen..i + 46 + nlen + elen) {
            let mut j = 0;
            while j + 4 <= extra.len() {
                let (id, n) = (u16_at(extra, j), u16_at(extra, j + 2) as usize);
                if id == 1 {
                    let mut k = j + 4;
                    if usize_ == 0xFFFF_FFFF {
                        usize_ = u64_at(extra, k);
                        k += 8;
                    }
                    if csize == 0xFFFF_FFFF {
                        csize = u64_at(extra, k);
                    }
                }
                j += 4 + n;
            }
        }
        // UTF-8 when flagged (or when it reads as such), else the old DOS code page
        let name = match std::str::from_utf8(raw) {
            Ok(s) => s.to_string(),
            Err(_) if flags & 0x800 != 0 => String::from_utf8_lossy(raw).into_owned(),
            Err(_) => raw.iter().map(|&c| c as char).collect(),
        };
        let is_dir = name.ends_with('/') || name.ends_with('\\');
        out.add(&name, usize_, is_dir);
        packed += csize;
        if flags & 1 != 0 {
            out.encrypted = true;
        }
        i += 46 + nlen + elen + clen;
    }
    out.packed = Some(packed);
}

fn list_zip(path: &str) -> Option<Listing> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let (offset, size) = zip_directory(&mut f, len)?;
    if size > 256 * 1024 * 1024 {
        return None;
    }
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut cd = vec![0u8; size as usize];
    f.read_exact(&mut cd).ok()?;
    let mut out = Listing::new("ZIP archive");
    zip_entries(&cd, &mut out);
    Some(out)
}

// ----- 7-Zip / NanaZip, and tar.exe

#[cfg(windows)]
fn on_path(exe: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file()).map(|p| p.to_string_lossy().to_string())
}

/// 7-Zip's or NanaZip's command line (not the windowed 7zG Extract uses).
#[cfg(windows)]
pub fn seven_zip() -> Option<String> {
    static FOUND: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            ["7z.exe", "7za.exe", "NanaZipC.exe"].iter().find_map(|n| on_path(n)).or_else(|| {
                ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var(v).ok()).find_map(|base| {
                    let p = format!("{base}\\7-Zip\\7z.exe");
                    std::path::Path::new(&p).is_file().then_some(p)
                })
            })
        })
        .clone()
}

/// A command's output, no window, cut off after `secs`.
#[cfg(windows)]
pub fn run(exe: &str, args: &[&str], secs: u64) -> Option<(String, String, bool)> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL: u32 = 0x4000;
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW | BELOW_NORMAL)
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let mut err = child.stderr.take()?;
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let err_reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.read_to_end(&mut b);
        b
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();
    let ok = status?.success();
    Some((String::from_utf8_lossy(&out).replace("\r\n", "\n"), String::from_utf8_lossy(&err).into_owned(), ok))
}

/// 7-Zip's machine-readable listing (`l -slt`): one "Key = value" block per entry.
pub fn parse_7z(out: &str, err: &str, ok: bool) -> Listing {
    let mut res = Listing::new("Archive");
    let (head, body) = out.split_once("\n----------\n").unwrap_or((out, ""));
    if let Some(t) = head.lines().rev().find_map(|l| l.strip_prefix("Type = ")) {
        res.kind = format!("{} archive", t.trim().to_uppercase());
    }
    let low = format!("{out}{err}").to_lowercase();
    if out.contains("Encrypted = +") || low.contains("wrong password") || low.contains("encrypted archive") {
        res.encrypted = true;
    }
    let mut packed: Option<u64> = None;
    let mut item: BTreeMap<&str, &str> = BTreeMap::new();
    let mut flush = |item: &mut BTreeMap<&str, &str>, res: &mut Listing| {
        if let Some(p) = item.get("Path") {
            let size = item.get("Size").and_then(|s| s.parse().ok()).unwrap_or(0);
            let is_dir = item.get("Folder") == Some(&"+") || item.get("Attributes").is_some_and(|a| a.starts_with('D'));
            res.add(p, size, is_dir);
            if let Some(ps) = item.get("Packed Size").and_then(|s| s.parse::<u64>().ok()) {
                packed = Some(packed.unwrap_or(0) + ps);
            }
        }
        item.clear();
    };
    for line in body.lines() {
        if line.trim().is_empty() {
            flush(&mut item, &mut res);
        } else if let Some((k, v)) = line.split_once(" = ") {
            item.insert(k.trim(), v.trim());
        }
    }
    flush(&mut item, &mut res);
    res.packed = packed;
    if res.files == 0 && res.dirs == 0 && !ok {
        res.error = if res.encrypted {
            "Encrypted archive: the file list is password-protected.".into()
        } else {
            err.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Can't read this archive.").to_string()
        };
    }
    res
}

/// tar.exe's `-tvf` lines: "drwxr-xr-x  0 user group  0 Jan  1 12:00 path".
pub fn parse_tar(out: &str, err: &str) -> Listing {
    let mut res = Listing::new("Archive");
    for line in out.lines() {
        let mut rest = line;
        let mut fields = Vec::new();
        for _ in 0..8 {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            fields.push(&rest[..end]);
            rest = &rest[end..];
        }
        let name = rest.strip_prefix(' ').unwrap_or(rest);
        let (Some(perm), Some(size)) = (fields.first(), fields.get(4).and_then(|s| s.parse::<u64>().ok())) else { continue };
        if perm.len() == 10 && !name.is_empty() {
            res.add(name, size, perm.starts_with('d'));
        }
    }
    if res.files == 0 && res.dirs == 0 {
        res.error = err.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Can't read this archive.").to_string();
    }
    res
}

#[cfg(windows)]
fn list_tar(path: &str) -> Listing {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    match run(&format!(r"{root}\System32\tar.exe"), &["-tvf", path], 30) {
        Some((out, err, _)) => {
            let mut r = parse_tar(&out, &err);
            let n = path.to_lowercase();
            if let Some(s) = TAR_SUFFIXES.iter().find(|s| n.ends_with(*s)) {
                r.kind = format!("{} archive", s.trim_start_matches('.').to_uppercase());
            }
            r
        }
        None => Listing { error: "Reading this archive took too long.".into(), ..Listing::new("Archive") },
    }
}

/// What's inside the archive. Touches the disk and may run 7-Zip: call it on a thread.
#[cfg(windows)]
pub fn read(path: &str) -> Option<Listing> {
    use std::os::windows::fs::MetadataExt;
    const CLOUD_ONLY: u32 = 0x1000 | 0x40000 | 0x400000;
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_dir() || meta.len() == 0 || meta.file_attributes() & CLOUD_ONLY != 0 || !is_listed(path) {
        return None;
    }
    let n = path.to_lowercase();
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    if ZIP_EXTS.contains(&ext) && let Some(l) = list_zip(path) {
        return Some(l); // else maybe another kind with a .zip name: 7-Zip may know it
    }
    if TAR_SUFFIXES.iter().any(|s| n.ends_with(s)) {
        return Some(list_tar(path));
    }
    match seven_zip() {
        Some(exe) => match run(&exe, &["l", "-slt", "-sccUTF-8", "-pBURROW_NO_PASSWORD", "--", path], 30) {
            Some((out, err, ok)) => Some(parse_7z(&out, &err, ok)),
            None => Some(Listing { error: "Reading this archive took too long.".into(), ..Listing::new("Archive") }),
        },
        None if ext == "zip" => Some(list_tar(path)),
        None => Some(list_tar(path)),
    }
}

// ----- shown as text

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", group(n), if n == 1 { one } else { many })
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[derive(Default)]
struct Node {
    dirs: BTreeMap<String, (String, Node)>,
    files: Vec<(String, u64)>,
}

impl Node {
    fn dir(&mut self, name: &str) -> &mut Node {
        &mut self.dirs.entry(name.to_lowercase()).or_insert_with(|| (name.to_string(), Node::default())).1
    }
}

/// The listing as lines of text (the first is the summary) with each line's colors.
pub fn lines(l: &Listing, human_size: &dyn Fn(u64) -> String) -> (String, Vec<Spans>) {
    let mut text: Vec<String> = Vec::new();
    let mut paint: Vec<Spans> = Vec::new();
    let mut put = |line: String, spans: Spans| {
        text.push(line);
        paint.push(spans);
    };
    let kind = if l.encrypted { format!("{} (encrypted)", l.kind) } else { l.kind.clone() };
    if !l.error.is_empty() && l.entries.is_empty() {
        put(kind, vec![]);
        put(String::new(), vec![]);
        put(l.error.clone(), vec![]);
        return (text.join("\n"), paint);
    }
    // folders without an entry of their own (common in zips) count too
    let mut folders = std::collections::BTreeSet::new();
    for (name, _, is_dir) in &l.entries {
        let low = name.to_lowercase();
        let mut parts: Vec<&str> = low.split('/').filter(|p| !p.is_empty()).collect();
        if !is_dir {
            parts.pop();
        }
        for i in 1..=parts.len() {
            folders.insert(parts[..i].join("/"));
        }
    }
    let dirs = l.dirs.max(folders.len() as u64);
    put(format!("{kind}  ·  {}, {}", plural(l.files, "file", "files"), plural(dirs, "folder", "folders")), vec![]);
    let mut second = format!("{} unpacked", human_size(l.size));
    if let Some(p) = l.packed.filter(|_| l.size > 0) {
        let smaller = 100.0 - p as f64 * 100.0 / l.size as f64;
        if smaller >= 1.0 {
            second.push_str(&format!("  ·  {smaller:.0}% smaller"));
        }
    }
    let n = second.len();
    put(second, vec![(0..n, Paint::Dim)]);
    put(String::new(), vec![]);
    // a tree: folders first, then files, each by name
    let mut root = Node::default();
    for (name, size, is_dir) in &l.entries {
        let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
        let Some((last, dirs)) = parts.split_last() else { continue };
        let mut node = &mut root;
        for d in dirs {
            node = node.dir(d);
        }
        if *is_dir {
            node.dir(last);
        } else {
            node.files.push((last.to_string(), *size));
        }
    }
    fn walk(node: &Node, depth: usize, out: &mut Vec<(String, Spans)>, human_size: &dyn Fn(u64) -> String) {
        let pad = "  ".repeat(depth);
        for (name, child) in node.dirs.values() {
            if out.len() >= MAX_LINES {
                return;
            }
            let line = format!("{pad}{name}/");
            out.push((line.clone(), vec![(pad.len()..line.len(), Paint::Folder)]));
            walk(child, depth + 1, out, human_size);
        }
        let mut files: Vec<&(String, u64)> = node.files.iter().collect();
        files.sort_by_key(|(n, _)| n.to_lowercase());
        for (name, size) in files {
            if out.len() >= MAX_LINES {
                return;
            }
            let line = format!("{pad}{name}    {}", human_size(*size));
            let from = pad.len() + name.len();
            out.push((line.clone(), vec![(from..line.len(), Paint::Dim)]));
        }
    }
    let mut tree = Vec::new();
    walk(&root, 0, &mut tree, human_size);
    let shown = tree.len();
    for (line, spans) in tree {
        put(line, spans);
    }
    let all = (l.files + dirs) as usize;
    if l.truncated || shown >= MAX_LINES {
        let more = format!("…and more ({} in all)", group(all as u64));
        let n = more.len();
        put(more, vec![(0..n, Paint::Dim)]);
    }
    (text.join("\n"), paint)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(n: u64) -> String {
        format!("{n} B")
    }

    /// A tiny zip, stored entries (no compression), made by hand.
    fn zip(names: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in names {
            let off = out.len() as u32;
            let mut local = vec![0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            local.extend((data.len() as u32).to_le_bytes());
            local.extend((data.len() as u32).to_le_bytes());
            local.extend((name.len() as u16).to_le_bytes());
            local.extend(0u16.to_le_bytes());
            out.extend(&local);
            out.extend(name.as_bytes());
            out.extend(*data);
            let mut c = vec![0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            c.extend((data.len() as u32).to_le_bytes());
            c.extend((data.len() as u32).to_le_bytes());
            c.extend((name.len() as u16).to_le_bytes());
            c.extend([0u8; 12]);
            c.extend(off.to_le_bytes());
            c.extend(name.as_bytes());
            cd.extend(c);
        }
        let cd_off = out.len() as u32;
        out.extend(&cd);
        let mut e = vec![0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0];
        e.extend((names.len() as u16).to_le_bytes());
        e.extend((names.len() as u16).to_le_bytes());
        e.extend((cd.len() as u32).to_le_bytes());
        e.extend(cd_off.to_le_bytes());
        e.extend(0u16.to_le_bytes());
        out.extend(e);
        out
    }

    #[test]
    fn reads_a_zip() {
        let z = zip(&[("docs/readme.md", b"hello"), ("a.txt", b"12345678"), ("src/x/y.rs", b"fn")]);
        let mut c = std::io::Cursor::new(&z);
        let (off, sz) = zip_directory(&mut c, z.len() as u64).unwrap();
        let mut l = Listing::new("ZIP archive");
        zip_entries(&z[off as usize..(off + sz) as usize], &mut l);
        assert_eq!((l.files, l.dirs, l.size), (3, 0, 15));
        let (text, paint) = lines(&l, &size);
        let t: Vec<&str> = text.lines().collect();
        assert_eq!(t[0], "ZIP archive  ·  3 files, 3 folders");
        assert_eq!(&t[3..], ["docs/", "  readme.md    5 B", "src/", "  x/", "    y.rs    2 B", "a.txt    8 B"]);
        assert_eq!(paint.len(), t.len());
        assert!(zip_directory(&mut std::io::Cursor::new(b"not a zip at all, no".to_vec()), 20).is_none());
    }

    #[test]
    fn parses_7z_and_tar() {
        let out = "7-Zip 24\n\n--\nPath = a.7z\nType = 7z\n\n----------\nPath = dir\nFolder = +\nSize = 0\n\nPath = dir\\f.txt\nFolder = -\nSize = 10\nPacked Size = 4\n\n";
        let l = parse_7z(out, "", true);
        assert_eq!((l.kind.as_str(), l.files, l.dirs, l.size, l.packed), ("7Z archive", 1, 1, 10, Some(4)));
        let l = parse_7z("", "ERROR: Wrong password", false);
        assert!(l.encrypted && l.error.starts_with("Encrypted"));
        let t = "drwxr-xr-x  0 me  grp      0 Jan  1 12:00 top/\n-rw-r--r--  0 me  grp     42 Jan  1  2024 top/my file.txt\n";
        let l = parse_tar(t, "");
        assert_eq!((l.files, l.dirs, l.size), (1, 1, 42));
        assert_eq!(l.entries[1].0, "top/my file.txt");
        assert!(is_listed("a.tar.gz") && is_listed("B.ZIP") && !is_listed("a.txt"));
    }
}
