//! A folder's entries, how they sort, and the text shown for them. No interface code here,
//! so all of it is unit-tested.

use std::sync::Arc;

use burrow_core::listing::{self, Item};

use crate::group::{self, Group};

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: f64,
    /// created, last opened (seconds since 1970)
    pub ctime: f64,
    pub atime: f64,
    /// Windows' attribute bits
    pub attrs: u32,
    pub ext: String,
    pub key: Vec<u8>,
    pub type_name: String,
    /// how wide the name is drawn (logical px); set by the loader
    pub name_w: f32,
    /// a search result's subfolder, under the open folder ("" right in it)
    pub place: String,
    /// a folder whose size is known (Everything's), shown in the Size column
    pub sized: bool,
    /// only in the cloud (OneDrive…): reading it would download it
    pub cloud: bool,
    /// its group (group.rs), when the list is grouped: where the group goes, and its heading
    pub group: Option<(u8, i64, Arc<str>)>,
}

impl Entry {
    pub fn new(item: Item, type_name: impl FnOnce(&str, bool) -> String) -> Self {
        let is_dir = item.is_dir();
        let ext = listing::extension(&item.name, is_dir);
        Entry {
            key: listing::natural_key(&item.name),
            type_name: type_name(&ext, is_dir),
            name_w: 0.0,
            place: String::new(),
            sized: false,
            group: None,
            cloud: item.attrs & (0x1000 | 0x40000 | 0x400000) != 0,
            ext,
            is_dir,
            size: item.size,
            mtime: item.mtime,
            ctime: item.ctime,
            atime: item.atime,
            attrs: item.attrs,
            name: item.name,
        }
    }

    /// Where it is, inside the open folder `folder`.
    pub fn path(&self, folder: &str) -> String {
        use burrow_core::walk::join;
        if self.place.is_empty() {
            join(folder, &self.name)
        } else if is_absolute(&self.place) {
            join(&self.place, &self.name) // a tag's list: each item's own folder
        } else {
            join(&join(folder, &self.place), &self.name)
        }
    }
}

/// The list's columns, in the Python app's order (their indexes are the same in both).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
    Name,
    Size,
    Type,
    Modified,
    Created,
    Accessed,
    Ext,
    Attrs,
    Status,
    /// media (media.rs): a video's or song's length, a picture's or video's size, the bit rate
    Length,
    Dims,
    Bitrate,
    /// a file's Git state (gitstatus.rs)
    Git,
}

impl Column {
    pub const ALL: [Column; 13] = [
        Column::Name,
        Column::Size,
        Column::Type,
        Column::Modified,
        Column::Created,
        Column::Accessed,
        Column::Ext,
        Column::Attrs,
        Column::Status,
        Column::Length,
        Column::Dims,
        Column::Bitrate,
        Column::Git,
    ];
    pub fn from_index(i: i32) -> Column {
        Self::ALL.get(i as usize).copied().unwrap_or(Column::Name)
    }
    pub fn index(self) -> i32 {
        self as i32
    }
    /// Its name in settings.json.
    pub fn key(self) -> &'static str {
        ["name", "size", "type", "modified", "created", "accessed", "ext", "attrs", "status", "length", "dimensions", "bitrate", "git"][self as usize]
    }
    pub fn from_key(k: &str) -> Option<Column> {
        Self::ALL.into_iter().find(|c| c.key() == k)
    }
    pub fn title(self) -> &'static str {
        ["Name", "Size", "Type", "Date modified", "Date created", "Date accessed", "Extension", "Attributes", "Status", "Length", "Dimensions", "Bit rate", "Git"][self as usize]
    }
    pub fn default_width(self) -> i64 {
        [340, 90, 150, 140, 140, 140, 80, 80, 62, 70, 100, 85, 80][self as usize]
    }
}

/// How the list is sorted: by a column, either way, folders on top or mixed in; and grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub col: Column,
    pub asc: bool,
    pub folders_first: bool,
    pub group: Group,
}

impl Default for Sort {
    fn default() -> Self {
        Sort { col: Column::Name, asc: true, folders_first: true, group: Group::None }
    }
}

const PINNED: u32 = 0x80000; // "Always keep on this device"
const UNPINNED: u32 = 0x100000; // "Free up space"
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x40000;
const RECALL_ON_DATA: u32 = 0x400000;
pub const CLOUD_BITS: u32 = PINNED | UNPINNED | OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA;

/// A synced folder's item: 3 always kept on this device, 1 online only, 2 on this device.
pub fn cloud_rank(attrs: u32, is_dir: bool) -> u8 {
    if attrs & PINNED != 0 {
        3
    } else if attrs & (RECALL_ON_DATA | OFFLINE | UNPINNED) != 0 || (is_dir && attrs & RECALL_ON_OPEN != 0) {
        1
    } else {
        2
    }
}

/// The Status column's mark, like Explorer's: a cloud (online only), a check (on this
/// device), a solid check (always kept).
pub fn cloud_mark(attrs: u32, is_dir: bool) -> &'static str {
    match cloud_rank(attrs, is_dir) {
        3 => "\u{EC61}",
        1 => "\u{E753}",
        _ => "\u{E930}",
    }
}

/// The Attributes column: R H S A C E L, and O for online only.
pub fn attr_string(attrs: u32) -> String {
    let mut s: String = [(0x1, 'R'), (0x2, 'H'), (0x4, 'S'), (0x20, 'A'), (0x800, 'C'), (0x4000, 'E'), (0x400, 'L')]
        .into_iter()
        .filter(|(bit, _)| attrs & bit != 0)
        .map(|(_, ch)| ch)
        .collect();
    if attrs & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA) != 0 {
        s.push('O');
    }
    s
}

/// By the column, then by natural name order (so the order never depends on how the disk
/// listed them); folders on top whichever way it goes, unless mixed. Then in groups, if so
/// chosen.
pub fn sort(entries: &mut [Entry], how: Sort) {
    sort_plain(entries, how);
    group::arrange(entries, how, crate::shell::calendar, crate::shell::local_day);
}

pub(crate) fn sort_plain(entries: &mut [Entry], how: Sort) {
    let lower = |e: &Entry| e.type_name.to_lowercase();
    entries.sort_by(|a, b| {
        let by_col = match how.col {
            Column::Name => a.key.cmp(&b.key),
            Column::Size => a.size.cmp(&b.size),
            Column::Type => lower(a).cmp(&lower(b)),
            Column::Modified => a.mtime.total_cmp(&b.mtime),
            Column::Created => a.ctime.total_cmp(&b.ctime),
            Column::Accessed => a.atime.total_cmp(&b.atime),
            Column::Ext => a.ext.cmp(&b.ext),
            Column::Attrs => a.attrs.cmp(&b.attrs),
            Column::Status => cloud_rank(a.attrs, a.is_dir).cmp(&cloud_rank(b.attrs, b.is_dir)),
            // read later, for the rows on screen only: by name until then
            Column::Length | Column::Dims | Column::Bitrate | Column::Git => std::cmp::Ordering::Equal,
        };
        let by_col = if how.asc { by_col } else { by_col.reverse() };
        let dirs = if how.folders_first { b.is_dir.cmp(&a.is_dir) } else { std::cmp::Ordering::Equal };
        dirs.then(by_col).then_with(|| a.key.cmp(&b.key))
    });
}

pub fn human_size(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let mut s = n as f64;
    for unit in ["KB", "MB", "GB", "TB", "PB"] {
        s /= 1024.0;
        if s < 1024.0 || unit == "PB" {
            return if s < 100.0 { format!("{s:.1} {unit}") } else { format!("{s:.0} {unit}") };
        }
    }
    String::new()
}

/// The parent folder, or None at a drive's root ("C:\") or a computer (\\pc); a share's
/// root (\\pc\share) is in its computer.
pub fn parent(path: &str) -> Option<String> {
    let t = path.trim_end_matches('\\');
    if t.len() <= 2 && t.ends_with(':') {
        return None;
    }
    if let Some(rest) = t.strip_prefix("\\\\") {
        if !rest.contains('\\') {
            return None;
        }
    }
    let i = t.rfind('\\')?;
    let p = &t[..i];
    Some(if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { p.to_string() })
}

/// A computer on the network (\\name), not a folder on it.
pub fn is_server(path: &str) -> bool {
    path.strip_prefix("\\\\").map(|r| r.trim_end_matches('\\')).is_some_and(|r| !r.is_empty() && !r.contains('\\'))
}

/// What a folder is called in its tab and the window title: its name, or "C:" for a drive.
pub fn display_name(path: &str) -> String {
    if path == "::drives" {
        return "Home".into(); // the Home page (home.rs)
    }
    if let Some(name) = path.strip_prefix("::tag:").and_then(crate::tags::name) {
        return format!("Tag: {name}");
    }
    if let Some(root) = crate::flat::of_place(path) {
        return format!("All files in {}", display_name(root));
    }
    if let Some(name) = crate::rclone::display_name(path) {
        return name;
    }
    if let Some(name) = crate::arcview::display_name(path) {
        return name;
    }
    if let Some(f) = crate::usage::of_place(path) {
        return format!("Disk usage of {}", display_name(f));
    }
    let t = path.trim_end_matches('\\');
    match t.rfind('\\') {
        Some(i) if i + 1 < t.len() => t[i + 1..].to_string(),
        _ => t.to_string(),
    }
}

/// "C:\x" or "\\pc\share": not a subfolder's name.
pub fn is_absolute(path: &str) -> bool {
    path.starts_with("\\\\") || (path.len() >= 2 && path.as_bytes()[1] == b':')
}

/// Tidies a typed path: / becomes \, "c:" gets its backslash, surrounding quotes and
/// spaces go, a trailing backslash is dropped (except on a drive's root).
pub fn normalize(typed: &str) -> String {
    let mut p = typed.trim().trim_matches('"').trim().replace('/', "\\");
    if p.len() == 2 && p.ends_with(':') {
        p.push('\\');
    }
    while p.len() > 3 && p.ends_with('\\') && !p.ends_with(":\\") {
        p.pop();
    }
    if p.len() >= 2 && p.as_bytes()[1] == b':' {
        p[..1].make_ascii_uppercase();
    }
    p
}

/// Replaces %NAME% with the environment variable's value (left as it is when unknown).
pub fn expand_vars(s: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => match var(&after[..j]) {
                Some(v) => {
                    out.push_str(&v);
                    rest = &after[j + 1..];
                }
                None => {
                    out.push('%');
                    rest = after;
                }
            },
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether a name contains the filter text (case doesn't matter), as type-to-filter uses.
pub fn matches(name: &str, needle_lower: &str) -> bool {
    needle_lower.is_empty() || name.to_lowercase().contains(needle_lower)
}

/// 1234567 -> "1,234,567"
pub fn thousands(n: usize) -> String {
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

/// Back/forward history: visiting a new folder drops anything ahead.
#[derive(Default)]
pub struct History {
    back: Vec<String>,
    forward: Vec<String>,
}

impl History {
    pub fn visit(&mut self, from: &str) {
        if !from.is_empty() {
            self.back.push(from.to_string());
        }
        self.forward.clear();
    }
    pub fn back(&mut self, current: &str) -> Option<String> {
        let p = self.back.pop()?;
        self.forward.push(current.to_string());
        Some(p)
    }
    pub fn forward(&mut self, current: &str) -> Option<String> {
        let p = self.forward.pop()?;
        self.back.push(current.to_string());
        Some(p)
    }
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, is_dir: bool, size: u64, mtime: f64) -> Entry {
        let item = Item { name: name.into(), attrs: if is_dir { 0x10 } else { 0x20 }, size, mtime, ctime: 0.0, atime: 0.0 };
        Entry::new(item, |ext, d| if d { "File folder".into() } else { format!("{} File", ext.to_uppercase()) })
    }

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn folders_first_natural_order() {
        let mut v = vec![e("file10.txt", false, 5, 1.0), e("b", true, 0, 0.0), e("file2.txt", false, 9, 3.0), e("A", true, 0, 2.0)];
        sort(&mut v, by(Column::Name, true));
        assert_eq!(names(&v), ["A", "b", "file2.txt", "file10.txt"]);
        sort(&mut v, by(Column::Name, false));
        assert_eq!(names(&v), ["b", "A", "file10.txt", "file2.txt"]);
    }

    fn by(col: Column, asc: bool) -> Sort {
        Sort { col, asc, ..Sort::default() }
    }

    #[test]
    fn mixed_sorting_puts_folders_among_files() {
        let mut v = vec![e("b.txt", false, 5, 2.0), e("a", true, 0, 3.0), e("c", true, 0, 1.0)];
        sort(&mut v, Sort { folders_first: false, ..by(Column::Name, true) });
        assert_eq!(names(&v), ["a", "b.txt", "c"]);
        sort(&mut v, Sort { folders_first: false, ..by(Column::Modified, false) });
        assert_eq!(names(&v), ["a", "b.txt", "c"]);
        sort(&mut v, Sort { folders_first: false, ..by(Column::Modified, true) });
        assert_eq!(names(&v), ["c", "b.txt", "a"]);
        sort(&mut v, by(Column::Modified, true));
        assert_eq!(names(&v), ["c", "a", "b.txt"]);
    }

    #[test]
    fn attributes_and_cloud_marks() {
        assert_eq!(attr_string(0x21), "RA");
        assert_eq!(attr_string(0x2 | 0x4 | 0x400000), "HSO");
        assert_eq!(cloud_rank(0x80000, false), 3);
        assert_eq!(cloud_rank(0x400000, false), 1);
        assert_eq!(cloud_rank(0x40000, true), 1);
        assert_eq!(cloud_rank(0x20, false), 2);
        assert_eq!(Column::from_key("accessed"), Some(Column::Accessed));
        assert_eq!(Column::from_index(Column::Status.index()), Column::Status);
    }

    #[test]
    fn by_size_date_and_type() {
        let mut v = vec![e("x.txt", false, 300, 1.0), e("y.png", false, 100, 3.0), e("z.txt", false, 100, 2.0), e("d", true, 0, 9.0)];
        sort(&mut v, by(Column::Size, true));
        assert_eq!(names(&v), ["d", "y.png", "z.txt", "x.txt"]);
        sort(&mut v, by(Column::Size, false));
        assert_eq!(names(&v), ["d", "x.txt", "y.png", "z.txt"]);
        sort(&mut v, by(Column::Modified, false));
        assert_eq!(names(&v), ["d", "y.png", "z.txt", "x.txt"]);
        sort(&mut v, by(Column::Type, true));
        assert_eq!(names(&v), ["d", "y.png", "x.txt", "z.txt"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(123456), "121 KB");
        assert_eq!(human_size(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn paths() {
        assert_eq!(parent("C:\\Users\\z"), Some("C:\\Users".into()));
        assert_eq!(parent("C:\\Users"), Some("C:\\".into()));
        assert_eq!(parent("C:\\"), None);
        assert_eq!(parent("\\\\pc\\share\\a"), Some("\\\\pc\\share".into()));
        assert_eq!(parent("\\\\pc\\share"), Some("\\\\pc".into()));
        assert_eq!(parent("\\\\pc"), None);
        assert!(is_server("\\\\pc") && is_server("\\\\pc\\"));
        assert!(!is_server("\\\\pc\\share") && !is_server("\\\\") && !is_server("C:\\"));
        assert_eq!(display_name("C:\\Users\\z"), "z");
        assert_eq!(display_name("C:\\"), "C:");
        assert_eq!(normalize(" \"c:/users/z/\" "), "C:\\users\\z");
        assert_eq!(normalize("d:"), "D:\\");
        assert_eq!(normalize("C:\\"), "C:\\");
        let var = |n: &str| (n.eq_ignore_ascii_case("userprofile")).then(|| "C:\\Users\\z".to_string());
        assert_eq!(expand_vars("%USERPROFILE%\\Desktop", var), "C:\\Users\\z\\Desktop");
        assert_eq!(expand_vars("100% %NOPE% x", var), "100% %NOPE% x");
    }

    #[test]
    fn filter_and_counts() {
        assert!(matches("Report2.PDF", "port2"));
        assert!(matches("anything", ""));
        assert!(!matches("notes.txt", "pdf"));
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn history() {
        let mut h = History::default();
        h.visit("a");
        h.visit("b");
        assert_eq!(h.back("c"), Some("b".into()));
        assert_eq!(h.back("b"), Some("a".into()));
        assert!(!h.can_back());
        assert_eq!(h.forward("a"), Some("b".into()));
        h.visit("b");
        assert!(!h.can_forward());
    }
}
