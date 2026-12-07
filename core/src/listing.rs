//! Reading a folder: every entry with its size, times and attributes, in one pass.
//!
//! Uses FindFirstFileExW with FindExInfoBasic (skips the 8.3 short name) and
//! FIND_FIRST_EX_LARGE_FETCH (bigger directory reads), which is what makes a big folder or a
//! network share quicker than one-entry-at-a-time reading.

use std::ffi::c_void;

pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_SYSTEM: u32 = 0x4;
pub const ATTR_DIRECTORY: u32 = 0x10;

#[derive(Debug, Clone)]
pub struct Item {
    pub name: String,
    pub attrs: u32,
    /// bytes; 0 for folders
    pub size: u64,
    /// seconds since 1970, as Python's os.stat gives them
    pub mtime: f64,
    pub ctime: f64,
    pub atime: f64,
}

impl Item {
    pub fn is_dir(&self) -> bool {
        self.attrs & ATTR_DIRECTORY != 0
    }
    pub fn hidden(&self) -> bool {
        self.attrs & (ATTR_HIDDEN | ATTR_SYSTEM) != 0 || self.name.starts_with('.')
    }
}

#[derive(Debug)]
pub enum ListError {
    /// A Windows error code.
    Os(u32),
    /// A name that isn't valid UTF-16 (Windows allows it; Python handles it instead).
    BadName,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
struct FindData {
    attrs: u32,
    created: FileTime,
    accessed: FileTime,
    written: FileTime,
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u16; 260],
    alt_name: [u16; 14],
    // three more DWORDs exist only on Mac builds of the SDK; not on Windows
}

const FIND_EX_INFO_BASIC: i32 = 1;
const FIND_EX_SEARCH_NAME_MATCH: i32 = 0;
const FIND_FIRST_EX_LARGE_FETCH: u32 = 2;
const INVALID_HANDLE: isize = -1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NO_MORE_FILES: u32 = 18;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindFirstFileExW(
        name: *const u16,
        info_level: i32,
        data: *mut FindData,
        search_op: i32,
        filter: *mut c_void,
        flags: u32,
    ) -> isize;
    fn FindNextFileW(handle: isize, data: *mut FindData) -> i32;
    fn FindClose(handle: isize) -> i32;
    fn GetLastError() -> u32;
}

struct Finder(isize);
impl Drop for Finder {
    fn drop(&mut self) {
        unsafe { FindClose(self.0) };
    }
}

/// FILETIME (100 ns since 1601) to Unix seconds, the way Python computes st_mtime.
fn unix_seconds(t: FileTime) -> f64 {
    let ticks = ((t.high as u64) << 32 | t.low as u64) as i64 - 116_444_736_000_000_000;
    // Python: nanoseconds as an integer, then divided by 1e9
    (ticks as i128 * 100) as f64 / 1e9
}

/// The search pattern for a folder, with the \\?\ prefix for long paths.
fn pattern(path: &str) -> Vec<u16> {
    let mut p = path.replace('/', "\\");
    if !p.ends_with('\\') {
        p.push('\\');
    }
    p.push('*');
    if p.len() >= 248 && !p.starts_with("\\\\?\\") {
        p = if let Some(rest) = p.strip_prefix("\\\\") {
            format!("\\\\?\\UNC\\{rest}")
        } else {
            format!("\\\\?\\{p}")
        };
    }
    p.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Everything in `path` except "." and "..". Hidden and system entries only with `show_hidden`.
pub fn list_dir(path: &str, show_hidden: bool) -> Result<Vec<Item>, ListError> {
    let pat = pattern(path);
    let mut data: FindData = unsafe { std::mem::zeroed() };
    let h = unsafe {
        FindFirstFileExW(
            pat.as_ptr(),
            FIND_EX_INFO_BASIC,
            &mut data,
            FIND_EX_SEARCH_NAME_MATCH,
            std::ptr::null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if h == INVALID_HANDLE {
        let err = unsafe { GetLastError() };
        // an empty drive root has no "." or "..": nothing matches
        return if err == ERROR_FILE_NOT_FOUND { Ok(Vec::new()) } else { Err(ListError::Os(err)) };
    }
    let finder = Finder(h);
    let mut out = Vec::new();
    loop {
        let len = data.name.iter().position(|&c| c == 0).unwrap_or(data.name.len());
        let raw = &data.name[..len];
        let dots = raw == [b'.' as u16] || raw == [b'.' as u16, b'.' as u16];
        if !dots {
            let name = String::from_utf16(raw).map_err(|_| ListError::BadName)?;
            let item = Item {
                attrs: data.attrs,
                size: if data.attrs & ATTR_DIRECTORY != 0 {
                    0
                } else {
                    (data.size_high as u64) << 32 | data.size_low as u64
                },
                mtime: unix_seconds(data.written),
                ctime: unix_seconds(data.created),
                atime: unix_seconds(data.accessed),
                name,
            };
            if show_hidden || !item.hidden() {
                out.push(item);
            }
        }
        if unsafe { FindNextFileW(finder.0, &mut data) } == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_FILES {
                break;
            }
            return Err(ListError::Os(err));
        }
    }
    Ok(out)
}

/// Sort key for "natural" name order (file2 before file10), case-insensitive, as bytes that
/// compare correctly with a plain byte comparison. Must match natural_key() in model.py:
/// the name lower-cased, split into runs of ASCII digits and other text; a number is
/// 0x01, its digit count without leading zeros (2 bytes, big-endian), then those digits;
/// text is 0x02 then its UTF-8 (which sorts by code point, like Python strings).
pub fn natural_key(name: &str) -> Vec<u8> {
    let lower = name.to_lowercase();
    let b = lower.as_bytes();
    let mut out = Vec::with_capacity(b.len() + 8);
    let mut i = 0;
    while i < b.len() {
        let start = i;
        if b[i].is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let mut digits = &b[start..i];
            while let [b'0', rest @ ..] = digits {
                digits = rest;
            }
            out.push(1);
            out.extend_from_slice(&(digits.len() as u16).to_be_bytes());
            out.extend_from_slice(digits);
        } else {
            while i < b.len() && !b[i].is_ascii_digit() {
                i += 1;
            }
            out.push(2);
            out.extend_from_slice(&b[start..i]);
        }
    }
    out
}

/// The extension the way Python's os.path.splitext finds it, without the dot, lower-cased:
/// "" for folders, names without a dot, and names that only start with dots (".bashrc").
pub fn extension(name: &str, is_dir: bool) -> String {
    if is_dir {
        return String::new();
    }
    match name.rfind('.') {
        Some(i) if name[..i].bytes().any(|c| c != b'.') => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["file10.txt", "File2.txt", "file1.txt", "a", "a1", "a01b", "a1a", "b", "10", "9"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, ["9", "10", "a", "a1", "a1a", "a01b", "b", "file1.txt", "File2.txt", "file10.txt"]);
    }

    #[test]
    fn extensions() {
        assert_eq!(extension("photo.JPG", false), "jpg");
        assert_eq!(extension(".bashrc", false), "");
        assert_eq!(extension("..a", false), "");
        assert_eq!(extension("a.", false), "");
        assert_eq!(extension("a.tar.gz", false), "gz");
        assert_eq!(extension("folder.d", true), "");
    }

    #[test]
    fn lists_a_folder() {
        let dir = std::env::temp_dir().join(format!("burrow_core_test_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("é 文件.txt"), b"12345").unwrap();
        let items = list_dir(dir.to_str().unwrap(), true).unwrap();
        let f = items.iter().find(|i| i.name == "é 文件.txt").unwrap();
        assert_eq!(f.size, 5);
        assert!(!f.is_dir());
        assert!(items.iter().any(|i| i.name == "sub" && i.is_dir()));
        assert_eq!(items.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(list_dir(dir.to_str().unwrap(), true), Err(ListError::Os(_))));
    }
}
