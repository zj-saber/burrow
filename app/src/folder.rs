//! A folder's entries, how they sort, and the text shown for them. No interface code here,
//! so all of it is unit-tested.

use burrow_core::listing::{self, Item};

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: f64,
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
            cloud: item.attrs & (0x1000 | 0x40000 | 0x400000) != 0,
            ext,
            is_dir,
            size: item.size,
            mtime: item.mtime,
            name: item.name,
        }
    }

    /// Where it is, inside the open folder `folder`.
    pub fn path(&self, folder: &str) -> String {
        use burrow_core::walk::join;
        if self.place.is_empty() { join(folder, &self.name) } else { join(&join(folder, &self.place), &self.name) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Size,
    Type,
    Modified,
}

impl Column {
    pub const ALL: [Column; 4] = [Column::Name, Column::Size, Column::Type, Column::Modified];
    pub fn from_index(i: i32) -> Column {
        Self::ALL.get(i as usize).copied().unwrap_or(Column::Name)
    }
    pub fn index(self) -> i32 {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0) as i32
    }
}

/// Folders first (always on top, whichever way the sort goes), then by the column; ties
/// broken by natural name order, so the order never depends on how the disk listed them.
pub fn sort(entries: &mut [Entry], col: Column, ascending: bool) {
    entries.sort_by(|a, b| {
        let by_col = match col {
            Column::Name => a.key.cmp(&b.key),
            Column::Size => a.size.cmp(&b.size),
            Column::Type => a.type_name.to_lowercase().cmp(&b.type_name.to_lowercase()),
            Column::Modified => a.mtime.total_cmp(&b.mtime),
        };
        let by_col = if ascending { by_col } else { by_col.reverse() };
        b.is_dir.cmp(&a.is_dir).then(by_col).then_with(|| a.key.cmp(&b.key))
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

/// The parent folder, or None at a drive's root ("C:\") or a share's root (\\pc\share).
pub fn parent(path: &str) -> Option<String> {
    let t = path.trim_end_matches('\\');
    if t.len() <= 2 && t.ends_with(':') {
        return None;
    }
    if let Some(rest) = t.strip_prefix("\\\\") {
        if rest.matches('\\').count() < 2 {
            return None;
        }
    }
    let i = t.rfind('\\')?;
    let p = &t[..i];
    Some(if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { p.to_string() })
}

/// What a folder is called in its tab and the window title: its name, or "C:" for a drive.
pub fn display_name(path: &str) -> String {
    let t = path.trim_end_matches('\\');
    match t.rfind('\\') {
        Some(i) if i + 1 < t.len() => t[i + 1..].to_string(),
        _ => t.to_string(),
    }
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
        sort(&mut v, Column::Name, true);
        assert_eq!(names(&v), ["A", "b", "file2.txt", "file10.txt"]);
        sort(&mut v, Column::Name, false);
        assert_eq!(names(&v), ["b", "A", "file10.txt", "file2.txt"]);
    }

    #[test]
    fn by_size_date_and_type() {
        let mut v = vec![e("x.txt", false, 300, 1.0), e("y.png", false, 100, 3.0), e("z.txt", false, 100, 2.0), e("d", true, 0, 9.0)];
        sort(&mut v, Column::Size, true);
        assert_eq!(names(&v), ["d", "y.png", "z.txt", "x.txt"]);
        sort(&mut v, Column::Size, false);
        assert_eq!(names(&v), ["d", "x.txt", "y.png", "z.txt"]);
        sort(&mut v, Column::Modified, false);
        assert_eq!(names(&v), ["d", "y.png", "z.txt", "x.txt"]);
        sort(&mut v, Column::Type, true);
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
        assert_eq!(parent("\\\\pc\\share"), None);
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
