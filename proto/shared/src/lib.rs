//! What every prototype shares: the folder's rows (folders first, natural order), size and
//! date text, and the sidebar's places. The prototypes differ only in how they draw.

pub use burrow_core::listing::Item;
use burrow_core::listing;

pub struct Row {
    pub name: String,
    pub is_dir: bool,
    pub size: String,
    pub modified: String,
}

/// A folder's rows: folders first, then files, each in natural name order (file2 < file10).
pub fn read(path: &str) -> Result<Vec<Row>, String> {
    let mut items = listing::list_dir(path, false).map_err(|e| match e {
        listing::ListError::Os(5) => "Access is denied".to_string(),
        listing::ListError::Os(c) => format!("Can't open this folder (error {c})"),
        listing::ListError::BadName => "A name in this folder can't be shown".to_string(),
    })?;
    let mut keyed: Vec<(bool, Vec<u8>, Item)> =
        items.drain(..).map(|i| (!i.is_dir(), listing::natural_key(&i.name), i)).collect();
    keyed.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(keyed
        .into_iter()
        .map(|(_, _, i)| Row {
            size: if i.is_dir() { String::new() } else { human_size(i.size) },
            modified: local_time(i.mtime),
            is_dir: i.is_dir(),
            name: i.name,
        })
        .collect())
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

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SystemTime {
    year: u16,
    month: u16,
    dow: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(ft: *const u64, st: *mut SystemTime) -> i32;
    fn SystemTimeToTzSpecificLocalTime(tz: *const u8, utc: *const SystemTime, local: *mut SystemTime) -> i32;
}

/// "2026-12-07 16:45" in local time, from Unix seconds.
pub fn local_time(unix: f64) -> String {
    let ft = (unix * 1e7) as i64 + 116_444_736_000_000_000;
    if ft <= 0 {
        return String::new();
    }
    let ft = ft as u64;
    let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
        {
            return String::new();
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", local.year, local.month, local.day, local.hour, local.minute)
}

/// The sidebar: (label, path).
pub fn places() -> Vec<(String, String)> {
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into());
    let mut v = vec![("Home".to_string(), home.clone())];
    for (label, sub) in [("Desktop", "Desktop"), ("Documents", "Documents"), ("Downloads", "Downloads"), ("Pictures", "Pictures")] {
        let p = format!("{home}\\{sub}");
        if std::path::Path::new(&p).is_dir() {
            v.push((label.to_string(), p));
        }
    }
    for letter in b'C'..=b'Z' {
        let p = format!("{}:\\", letter as char);
        if std::path::Path::new(&p).is_dir() {
            v.push((format!("Drive {}:", letter as char), p));
        }
    }
    v
}

/// The folder to open first: the command line's, else Home.
pub fn start_folder() -> String {
    std::env::args().nth(1).unwrap_or_else(|| std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into()))
}

pub fn parent(path: &str) -> Option<String> {
    let t = path.trim_end_matches('\\');
    let i = t.rfind('\\')?;
    let p = &t[..i];
    Some(if p.len() == 2 && p.ends_with(':') { format!("{p}\\") } else { p.to_string() })
}

pub fn join(dir: &str, name: &str) -> String {
    burrow_core::walk::join(dir, name)
}
