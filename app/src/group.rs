//! Grouping (Sort ▸ Group by): the list under headings, "Today", "Yesterday", "PDF File",
//! "Large"… with how many each has. A layout's setting like the sort, so it's kept for every
//! folder or a folder's own. Inside a group the list's sort holds. Folders get a group of
//! their own, first, where a file's group makes no sense for them (type, kind, size).
//!
//! `folder::sort` calls `arrange`, which puts the entries in their groups' order and marks
//! each with its heading; `heads` finds where the headings go in the rows shown. Ungrouped,
//! neither does anything.

use std::collections::HashMap;
use std::sync::Arc;

use crate::folder::{Column, Entry, Sort};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    None,
    Name,
    Modified,
    Created,
    Type,
    /// types of a kind together: Pictures, Videos, Documents…
    Kind,
    Size,
}

impl Group {
    /// As the menu lists them.
    pub const ALL: [Group; 7] = [Group::None, Group::Name, Group::Modified, Group::Created, Group::Type, Group::Kind, Group::Size];

    /// Its name in settings.json, and in the menu's ids.
    pub fn key(self) -> &'static str {
        match self {
            Group::None => "none",
            Group::Name => "name",
            Group::Modified => "modified",
            Group::Created => "created",
            Group::Type => "type",
            Group::Kind => "kind",
            Group::Size => "size",
        }
    }
    pub fn from_key(k: &str) -> Option<Group> {
        Self::ALL.into_iter().find(|g| g.key() == k)
    }
    pub fn title(self) -> &'static str {
        match self {
            Group::None => "None",
            Group::Name => "Name",
            Group::Modified => "Date modified",
            Group::Created => "Date created",
            Group::Type => "Type",
            Group::Kind => "Kind",
            Group::Size => "Size",
        }
    }
    fn column(self) -> Option<Column> {
        match self {
            Group::None | Group::Kind => None,
            Group::Name => Some(Column::Name),
            Group::Modified => Some(Column::Modified),
            Group::Created => Some(Column::Created),
            Group::Type => Some(Column::Type),
            Group::Size => Some(Column::Size),
        }
    }
}

/// Today, in days since 1970 (local time), and the day weeks start on (0 Monday … 6 Sunday).
#[derive(Clone, Copy)]
pub struct Calendar {
    pub today: i64,
    pub week_start: i64,
}

/// A heading over the rows from `row` on.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub row: usize,
    pub title: Arc<str>,
    pub count: usize,
}

/// Year and month of a day since 1970 (the civil calendar).
fn year_month(day: i64) -> (i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as i64, month)
}

/// A day's group: its place (the newest first) and heading.
fn day_group(day: i64, cal: Calendar) -> (i64, String) {
    let since_week_start = (cal.today + 3 - cal.week_start).rem_euclid(7); // (1970-01-01 was a Thursday)
    let week = cal.today - since_week_start;
    let ((y, m), (ty, tm)) = (year_month(day), year_month(cal.today));
    let months = (ty * 12 + tm) - (y * 12 + m);
    let (rank, text) = match day {
        d if d > cal.today => (0, "In the future"),
        d if d == cal.today => (1, "Today"),
        d if d == cal.today - 1 => (2, "Yesterday"),
        d if d >= week => (3, "Earlier this week"),
        d if d >= week - 7 => (4, "Last week"),
        _ if months == 0 => (5, "Earlier this month"),
        _ if months == 1 => (6, "Last month"),
        _ if y == ty => (7, "Earlier this year"),
        _ => return (8 + ty - y, y.to_string()),
    };
    (rank, text.to_string())
}

fn size_group(n: u64) -> (i64, &'static str) {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    match n {
        0 => (0, "Empty"),
        n if n < 16 * KB => (1, "Tiny (under 16 KB)"),
        n if n < MB => (2, "Small (16 KB – 1 MB)"),
        n if n < 128 * MB => (3, "Medium (1 – 128 MB)"),
        n if n < GB => (4, "Large (128 MB – 1 GB)"),
        n if n < 4 * GB => (5, "Huge (1 – 4 GB)"),
        _ => (6, "Gigantic (4 GB and up)"),
    }
}

/// What sort of file an extension (lower-case, no dot) is.
fn kind_group(ext: &str) -> (i64, &'static str) {
    match ext {
        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "heif" | "avif" | "jxl" | "svg" | "ico" | "psd" | "ai"
        | "xcf" | "kra" | "raw" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "orf" | "rw2" | "raf" => (0, "Pictures"),
        "mp4" | "m4v" | "mov" | "mkv" | "avi" | "wmv" | "webm" | "mpg" | "mpeg" | "ts" | "m2ts" | "mts" | "3gp" | "flv" | "vob" | "ogv" => (1, "Videos"),
        "mp3" | "m4a" | "m4b" | "aac" | "flac" | "wav" | "wma" | "ogg" | "opus" | "aiff" | "aif" | "ape" | "mid" | "midi" | "m3u" | "m3u8" => (2, "Music"),
        "pdf" | "doc" | "docx" | "docm" | "dot" | "dotx" | "rtf" | "odt" | "xls" | "xlsx" | "xlsm" | "xlsb" | "xltx" | "ods" | "csv" | "tsv" | "ppt" | "pptx"
        | "pptm" | "pps" | "ppsx" | "potx" | "odp" | "txt" | "md" | "log" | "epub" | "mobi" | "azw3" | "djvu" | "xps" | "one" | "pub" | "vsd" | "vsdx" | "msg"
        | "eml" | "srt" | "ass" | "vtt" => (3, "Documents"),
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" | "cab" | "iso" | "img" => (4, "Archives"),
        "exe" | "msi" | "msix" | "appx" | "msixbundle" | "appxbundle" | "com" | "scr" | "lnk" | "url" | "apk" | "jar" => (5, "Programs and shortcuts"),
        "py" | "pyw" | "rs" | "js" | "mjs" | "cjs" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "java" | "kt" | "go" | "rb" | "php" | "swift"
        | "lua" | "sql" | "sh" | "bat" | "cmd" | "ps1" | "vbs" | "ahk" | "html" | "htm" | "css" | "scss" | "json" | "xml" | "yaml" | "yml" | "toml" | "ini"
        | "cfg" | "conf" | "slint" | "ipynb" => (6, "Code and settings"),
        _ => (7, "Other"),
    }
}

fn name_group(name: &str) -> (i64, String) {
    match name.chars().next() {
        Some(c) if c.is_ascii_digit() => (1, "0 – 9".into()),
        Some(c) if c.is_alphabetic() => {
            let up = c.to_uppercase().next().unwrap_or(c);
            (2 + up as i64, up.to_string())
        }
        _ => (0, "Symbols".into()),
    }
}

/// Groups' places: `band` keeps Folders first and "No date" last whichever way the rest goes.
const FIRST: u8 = 0;
const MIDDLE: u8 = 1;
const LAST: u8 = 2;

/// Puts sorted entries into their groups (each keeping its order inside), and marks them.
/// `day` gives a time's local day since 1970 (None: no time). Groups go A to Z, small to
/// large, and dates newest first; sorted by the same column, they go the way the sort does.
pub fn arrange(entries: &mut [Entry], how: Sort, cal: impl FnOnce() -> Calendar, day: impl Fn(f64) -> Option<i64>) {
    let by = how.group;
    if by == Group::None {
        for e in entries.iter_mut() {
            e.group = None;
        }
        return;
    }
    let dates = matches!(by, Group::Modified | Group::Created);
    let same = by.column() == Some(how.col);
    // dates' places already count from the newest
    let turned = same && how.asc == dates;
    let cal = if dates { cal() } else { Calendar { today: 0, week_start: 0 } };
    // types: their places are the alphabet's
    let mut kinds: Vec<String> = vec![];
    if by == Group::Type {
        let mut seen: HashMap<&str, ()> = HashMap::new();
        kinds = entries.iter().filter(|e| !e.is_dir && seen.insert(&e.type_name, ()).is_none()).map(|e| e.type_name.to_lowercase()).collect();
        kinds.sort_unstable();
        kinds.dedup();
    }
    let mut titles: HashMap<(u8, i64), Arc<str>> = HashMap::new();
    let mut of_day: HashMap<i64, (i64, String)> = HashMap::new();
    let mut of_type: HashMap<String, i64> = HashMap::new();
    for e in entries.iter_mut() {
        let time = if by == Group::Created { e.ctime } else { e.mtime };
        let mut mark = |band: u8, rank: i64, title: &str| {
            let title = titles.entry((band, rank)).or_insert_with(|| title.into()).clone();
            (band, if turned && band == MIDDLE { -rank } else { rank }, title)
        };
        let g = match by {
            Group::Type | Group::Kind | Group::Size if e.is_dir => mark(FIRST, 0, "Folders"),
            Group::Type => {
                let rank = match of_type.get(&e.type_name) {
                    Some(&r) => r,
                    None => {
                        let r = kinds.binary_search(&e.type_name.to_lowercase()).unwrap_or(0) as i64;
                        of_type.insert(e.type_name.clone(), r);
                        r
                    }
                };
                mark(MIDDLE, rank, if e.type_name.is_empty() { "Other" } else { &e.type_name })
            }
            Group::Kind => {
                let (rank, title) = kind_group(&e.ext);
                mark(MIDDLE, rank, title)
            }
            Group::Size => {
                let (rank, title) = size_group(e.size);
                mark(MIDDLE, rank, title)
            }
            Group::Name => {
                let (rank, title) = name_group(&e.name);
                mark(MIDDLE, rank, &title)
            }
            _ => match day(time) {
                Some(d) => {
                    let (rank, title) = of_day.entry(d).or_insert_with(|| day_group(d, cal));
                    mark(MIDDLE, *rank, title)
                }
                None => mark(LAST, 0, "No date"),
            },
        };
        e.group = Some(g);
    }
    // (stable: the sort's order stays inside each group)
    entries.sort_by_key(|e| e.group.as_ref().map(|g| (g.0, g.1)));
}

/// The headings over the rows shown (`groups`: each row's, in order); none when ungrouped.
pub fn heads<'a>(groups: impl Iterator<Item = Option<&'a Arc<str>>>) -> Vec<Head> {
    let mut v: Vec<Head> = vec![];
    for (row, g) in groups.enumerate() {
        let Some(g) = g else { continue };
        match v.last_mut() {
            Some(h) if h.title == *g => h.count += 1,
            _ => v.push(Head { row, title: g.clone(), count: 1 }),
        }
    }
    v
}

// ----- lines: the rows with a line for each heading among them

/// The line row `row` is on.
pub fn line_of(heads: &[Head], row: usize) -> usize {
    row + heads.partition_point(|h| h.row <= row)
}

/// What line `line` shows: a heading (Err, its index) or a row.
pub fn at_line(heads: &[Head], line: usize) -> Result<usize, usize> {
    // heading k is on line heads[k].row + k
    let mut lo = 0;
    let mut hi = heads.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if heads[mid].row + mid <= line { lo = mid + 1 } else { hi = mid }
    }
    match lo {
        0 => Ok(line),
        k if heads[k - 1].row + k - 1 == line => Err(k - 1),
        k => Ok(line - k),
    }
}

/// The first row on line `line` or under it.
pub fn row_from(heads: &[Head], line: usize) -> usize {
    match at_line(heads, line) {
        Ok(row) => row,
        Err(h) => heads[h].row,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder;
    use burrow_core::listing::Item;

    const DAY: f64 = 86_400.0;
    const TODAY: i64 = 20_809; // Tuesday 2026-12-22

    fn entry(name: &str, dir: bool, size: u64, days_ago: i64) -> Entry {
        let mtime = if days_ago == i64::MAX { 0.0 } else { (TODAY - days_ago) as f64 * DAY + 3600.0 };
        let item = Item { name: name.into(), attrs: if dir { 0x10 } else { 0x20 }, size, mtime, ctime: mtime, atime: mtime };
        Entry::new(item, |ext, dir| if dir { "File folder".into() } else { format!("{} File", ext.to_uppercase()) })
    }

    /// Sorted and grouped, as "Heading: a b | Heading: c".
    fn shown(v: &[Entry], how: Sort) -> String {
        let mut v = v.to_vec();
        folder::sort_plain(&mut v, how);
        let day = |t: f64| (t != 0.0).then(|| (t / DAY).floor() as i64);
        arrange(&mut v, how, || Calendar { today: TODAY, week_start: 0 }, day);
        let hs = heads(v.iter().map(|e| e.group.as_ref().map(|g| &g.2)));
        hs.iter()
            .map(|h| format!("{}: {}", h.title, v[h.row..h.row + h.count].iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(" ")))
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn by(group: Group, col: Column, asc: bool) -> Sort {
        Sort { col, asc, folders_first: true, group }
    }

    #[test]
    fn the_calendar() {
        assert_eq!(year_month(TODAY), (2026, 12));
        assert_eq!(year_month(0), (1970, 1));
        assert_eq!(year_month(-1), (1969, 12));
        assert_eq!(year_month(11_016), (2000, 2)); // February 29
        assert_eq!(year_month(11_017), (2000, 3));
        let title = |ago: i64, start: i64| day_group(TODAY - ago, Calendar { today: TODAY, week_start: start }).1;
        assert_eq!(title(-1, 0), "In the future");
        assert_eq!(title(0, 0), "Today");
        assert_eq!(title(1, 0), "Yesterday"); // Monday
        assert_eq!(title(2, 0), "Last week"); // Sunday, when weeks start on Monday
        assert_eq!(title(2, 6), "Earlier this week"); // ...and when they start on Sunday
        assert_eq!(title(8, 0), "Last week");
        assert_eq!(title(9, 0), "Earlier this month");
        assert_eq!(title(22, 0), "Last month"); // November 30
        assert_eq!(title(60, 0), "Earlier this year");
        assert_eq!(title(400, 0), "2025");
        // January: last month is last year's December
        let jan = Calendar { today: TODAY + 28, week_start: 0 };
        assert_eq!(day_group(TODAY, jan).1, "Last month");
        // places never go back as days get older
        let ranks: Vec<i64> = (0..3000).map(|a| day_group(TODAY - a, jan).0).collect();
        assert!(ranks.is_sorted());
    }

    #[test]
    fn groups_go_their_way() {
        let v = [
            entry("b.txt", false, 10, 0),
            entry("sub", true, 0, 1),
            entry("a.pdf", false, 5 << 20, 400),
            entry("c.txt", false, 0, 1),
            entry("7z.exe", false, 2 << 30, 0),
            entry("_x.txt", false, 20 << 10, i64::MAX),
        ];
        let name = |g| shown(&v, by(g, Column::Name, true));
        assert_eq!(name(Group::Modified), "Today: 7z.exe b.txt | Yesterday: sub c.txt | 2025: a.pdf | No date: _x.txt");
        assert_eq!(name(Group::Type), "Folders: sub | EXE File: 7z.exe | PDF File: a.pdf | TXT File: _x.txt b.txt c.txt");
        assert_eq!(name(Group::Kind), "Folders: sub | Documents: _x.txt a.pdf b.txt c.txt | Programs and shortcuts: 7z.exe");
        assert_eq!((kind_group("jpg").1, kind_group("mkv").1, kind_group("flac").1, kind_group("7z").1, kind_group("").1), ("Pictures", "Videos", "Music", "Archives", "Other"));
        assert_eq!(
            name(Group::Size),
            "Folders: sub | Empty: c.txt | Tiny (under 16 KB): b.txt | Small (16 KB – 1 MB): _x.txt | Medium (1 – 128 MB): a.pdf | Huge (1 – 4 GB): 7z.exe"
        );
        assert_eq!(name(Group::Name), "Symbols: _x.txt | 0 – 9: 7z.exe | A: a.pdf | B: b.txt | C: c.txt | S: sub");
        assert_eq!(name(Group::None), "");
        // sorted by the same column, the groups follow the sort's direction
        assert_eq!(shown(&v, by(Group::Modified, Column::Modified, false)), "Today: b.txt 7z.exe | Yesterday: sub c.txt | 2025: a.pdf | No date: _x.txt".replace("b.txt 7z.exe", "7z.exe b.txt"));
        assert_eq!(shown(&v, by(Group::Modified, Column::Modified, true)), "2025: a.pdf | Yesterday: sub c.txt | Today: 7z.exe b.txt | No date: _x.txt");
        assert_eq!(shown(&v, by(Group::Type, Column::Type, false)), "Folders: sub | TXT File: _x.txt b.txt c.txt | PDF File: a.pdf | EXE File: 7z.exe");
        // ...by another, only the insides turn
        assert_eq!(shown(&v, by(Group::Type, Column::Name, false)), "Folders: sub | EXE File: 7z.exe | PDF File: a.pdf | TXT File: c.txt b.txt _x.txt");
    }

    #[test]
    fn lines_and_rows() {
        let h = |row, count| Head { row, title: "x".into(), count };
        let heads = [h(0, 2), h(2, 1), h(3, 3)];
        // lines: H 0 1 H 2 H 3 4 5
        assert_eq!((0..6).map(|r| line_of(&heads, r)).collect::<Vec<_>>(), [1, 2, 4, 6, 7, 8]);
        let at: Vec<_> = (0..9).map(|l| at_line(&heads, l)).collect();
        assert_eq!(at, [Err(0), Ok(0), Ok(1), Err(1), Ok(2), Err(2), Ok(3), Ok(4), Ok(5)]);
        assert_eq!(row_from(&heads, 3), 2);
        assert_eq!(row_from(&heads, 4), 2);
        assert_eq!((line_of(&[], 7), at_line(&[], 7)), (7, Ok(7)));
    }
}
