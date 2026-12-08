//! burrow_core: the parts of Burrow that benefit from native speed.
//!
//! A plain C-ABI DLL loaded with ctypes (burrow/fastcore.py), so it doesn't depend on the
//! Python version. Rules for every exported function:
//! - never panics across the boundary: work runs inside `guard`, a panic becomes an error code;
//! - results that aren't plain numbers come back as a buffer allocated here, which Python
//!   copies and hands back to `burrow_core_free`;
//! - text crosses as UTF-8 (pointer + length), never NUL-terminated.
//! If anything here fails or is missing, Burrow uses its Python code instead.

use std::panic::{AssertUnwindSafe, catch_unwind};

pub mod jpeg;
pub mod listing;
pub mod search;
pub mod sizes;
pub mod walk;

/// Bumped whenever an exported signature changes; Python refuses a DLL with another number.
pub const ABI: u32 = 5;

/// Result codes.
pub const OK: i32 = 0;
pub const ERR_ARGS: i32 = 1;
pub const ERR_OS: i32 = 2;
pub const ERR_BAD_NAME: i32 = 3;
pub const ERR_PANIC: i32 = 99;

fn guard(f: impl FnOnce() -> i32) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(ERR_PANIC)
}

/// Hand a byte buffer to the caller (freed with `burrow_core_free`).
unsafe fn give(bytes: Vec<u8>, out: *mut *mut u8, out_len: *mut usize) {
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    unsafe {
        *out_len = len;
        *out = Box::into_raw(boxed) as *mut u8;
    }
}

unsafe fn input<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

#[unsafe(no_mangle)]
pub extern "C" fn burrow_core_abi() -> u32 {
    ABI
}

/// The crate version as UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_version(out: *mut *mut u8, out_len: *mut usize) -> i32 {
    if out.is_null() || out_len.is_null() {
        return ERR_ARGS;
    }
    guard(|| {
        unsafe { give(env!("CARGO_PKG_VERSION").as_bytes().to_vec(), out, out_len) };
        OK
    })
}

/// Returns the UTF-8 text it was given: proves the buffer round trip (non-ASCII included)
/// when Burrow loads the DLL, before any real work is trusted to it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_echo(
    ptr: *const u8,
    len: usize,
    out: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if out.is_null() || out_len.is_null() {
        return ERR_ARGS;
    }
    guard(|| {
        let Some(bytes) = (unsafe { input(ptr, len) }) else { return ERR_ARGS };
        let Ok(text) = std::str::from_utf8(bytes) else { return ERR_ARGS };
        unsafe { give(text.as_bytes().to_vec(), out, out_len) };
        OK
    })
}

/// Deliberately panics, so the test can check a panic becomes an error code, not a crash.
#[unsafe(no_mangle)]
pub extern "C" fn burrow_core_selftest_panic() -> i32 {
    guard(|| panic!("selftest"))
}

/// Frees a buffer this library handed out.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let slice = std::ptr::slice_from_raw_parts_mut(ptr, len);
        drop(unsafe { Box::from_raw(slice) });
    }
}

/// Lists a folder (see listing.rs), sorted by natural name order, as one buffer:
///   header  <IIII  count, offset of names, offset of extensions, offset of keys
///   records <IQdddII per entry: attributes, size, mtime, ctime, atime, key offset, key length
///   names   UTF-8, separated by NUL;  extensions  the same;  keys  bytes at the offsets given
/// Returns ERR_OS (code in *os_error) or ERR_BAD_NAME when Python should read it instead.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_list_dir(
    path: *const u8,
    path_len: usize,
    show_hidden: u8,
    out: *mut *mut u8,
    out_len: *mut usize,
    os_error: *mut u32,
) -> i32 {
    if out.is_null() || out_len.is_null() || os_error.is_null() {
        return ERR_ARGS;
    }
    guard(|| {
        let Some(bytes) = (unsafe { input(path, path_len) }) else { return ERR_ARGS };
        let Ok(path) = std::str::from_utf8(bytes) else { return ERR_ARGS };
        let items = match listing::list_dir(path, show_hidden != 0) {
            Ok(items) => items,
            Err(listing::ListError::Os(code)) => {
                unsafe { *os_error = code };
                return ERR_OS;
            }
            Err(listing::ListError::BadName) => return ERR_BAD_NAME,
        };
        let mut rows: Vec<(Vec<u8>, listing::Item)> =
            items.into_iter().map(|i| (listing::natural_key(&i.name), i)).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));

        const HEADER: usize = 16;
        const RECORD: usize = 4 + 8 + 8 * 3 + 4 + 4;
        let mut names = String::new();
        let mut exts = String::new();
        let mut keys: Vec<u8> = Vec::new();
        let mut recs: Vec<u8> = Vec::with_capacity(rows.len() * RECORD);
        for (n, (key, item)) in rows.iter().enumerate() {
            if n > 0 {
                names.push('\0');
                exts.push('\0');
            }
            names.push_str(&item.name);
            exts.push_str(&listing::extension(&item.name, item.is_dir()));
            recs.extend_from_slice(&item.attrs.to_le_bytes());
            recs.extend_from_slice(&item.size.to_le_bytes());
            recs.extend_from_slice(&item.mtime.to_le_bytes());
            recs.extend_from_slice(&item.ctime.to_le_bytes());
            recs.extend_from_slice(&item.atime.to_le_bytes());
            recs.extend_from_slice(&(keys.len() as u32).to_le_bytes());
            recs.extend_from_slice(&(key.len() as u32).to_le_bytes());
            keys.extend_from_slice(key);
        }
        let names_at = HEADER + recs.len();
        let exts_at = names_at + names.len();
        let keys_at = exts_at + exts.len();
        let mut buf = Vec::with_capacity(keys_at + keys.len());
        for v in [rows.len(), names_at, exts_at, keys_at] {
            buf.extend_from_slice(&(v as u32).to_le_bytes());
        }
        buf.extend_from_slice(&recs);
        buf.extend_from_slice(names.as_bytes());
        buf.extend_from_slice(exts.as_bytes());
        buf.extend_from_slice(&keys);
        unsafe { give(buf, out, out_len) };
        OK
    })
}

// ----- search ---------------------------------------------------------------------------
static SEARCHES: std::sync::Mutex<Vec<(u64, std::sync::Arc<search::Search>)>> = std::sync::Mutex::new(Vec::new());
static NEXT_SEARCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Starts searching `root` and its subfolders for names matching `query` (see search.rs).
/// Returns an id for burrow_core_search_take / _cancel, or 0 if it couldn't start.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_search_start(
    root: *const u8,
    root_len: usize,
    query: *const u8,
    query_len: usize,
    show_hidden: u8,
    limit: u32,
    threads: u32,
) -> u64 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(r), Some(q)) = (unsafe { input(root, root_len) }, unsafe { input(query, query_len) }) else {
            return 0;
        };
        let (Ok(r), Ok(q)) = (std::str::from_utf8(r), std::str::from_utf8(q)) else { return 0 };
        let q = search::Query::new(q);
        if q.is_empty() {
            return 0;
        }
        let s = search::start(r, q, show_hidden != 0, limit as usize, threads as usize);
        let id = NEXT_SEARCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        SEARCHES.lock().unwrap().push((id, s));
        id
    }))
    .unwrap_or(0)
}

/// Hits found since the last call, as one buffer:
///   header  <II  count, offset of paths;  records <IQddd per hit: attributes, size, mtime,
///   ctime, atime;  paths  UTF-8 full paths separated by NUL.
/// *done is 1 once the search has finished and everything has been taken (the id is then
/// forgotten). ERR_ARGS for an unknown id.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_search_take(
    id: u64,
    out: *mut *mut u8,
    out_len: *mut usize,
    done: *mut u8,
) -> i32 {
    if out.is_null() || out_len.is_null() || done.is_null() {
        return ERR_ARGS;
    }
    guard(|| {
        let s = {
            let list = SEARCHES.lock().unwrap();
            match list.iter().find(|(i, _)| *i == id) {
                Some((_, s)) => s.clone(),
                None => return ERR_ARGS,
            }
        };
        let (hits, finished) = s.take();
        if finished {
            SEARCHES.lock().unwrap().retain(|(i, _)| *i != id);
        }
        let mut recs = Vec::with_capacity(hits.len() * 36);
        let mut paths = String::new();
        for (n, h) in hits.iter().enumerate() {
            if n > 0 {
                paths.push('\0');
            }
            paths.push_str(&h.path);
            recs.extend_from_slice(&h.item.attrs.to_le_bytes());
            recs.extend_from_slice(&h.item.size.to_le_bytes());
            recs.extend_from_slice(&h.item.mtime.to_le_bytes());
            recs.extend_from_slice(&h.item.ctime.to_le_bytes());
            recs.extend_from_slice(&h.item.atime.to_le_bytes());
        }
        let mut buf = Vec::with_capacity(8 + recs.len() + paths.len());
        buf.extend_from_slice(&(hits.len() as u32).to_le_bytes());
        buf.extend_from_slice(&((8 + recs.len()) as u32).to_le_bytes());
        buf.extend_from_slice(&recs);
        buf.extend_from_slice(paths.as_bytes());
        unsafe {
            *done = finished as u8;
            give(buf, out, out_len);
        }
        OK
    })
}

/// Stops a search and forgets it (its threads finish the folder they're in, then quit).
#[unsafe(no_mangle)]
pub extern "C" fn burrow_core_search_cancel(id: u64) {
    let _ = catch_unwind(|| {
        let mut list = SEARCHES.lock().unwrap();
        if let Some(pos) = list.iter().position(|(i, _)| *i == id) {
            list[pos].1.cancel();
            list.remove(pos);
        }
    });
}

// ----- folder sizes -----------------------------------------------------------------------
static SIZINGS: std::sync::Mutex<Vec<(u64, std::sync::Arc<sizes::Sizing>)>> = std::sync::Mutex::new(Vec::new());

/// Starts adding up a folder (see sizes.rs). Returns an id for burrow_core_size_poll /
/// _cancel, or 0 if it couldn't start.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_size_start(root: *const u8, root_len: usize, threads: u32) -> u64 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(r) = (unsafe { input(root, root_len) }) else { return 0 };
        let Ok(r) = std::str::from_utf8(r) else { return 0 };
        let s = sizes::start(r, threads as usize);
        let id = NEXT_SEARCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        SIZINGS.lock().unwrap().push((id, s));
        id
    }))
    .unwrap_or(0)
}

/// The totals so far: bytes, files, folders, and *done = 1 once finished (the id is then
/// forgotten). ERR_ARGS for an unknown id.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_size_poll(
    id: u64,
    bytes: *mut u64,
    files: *mut u64,
    dirs: *mut u64,
    done: *mut u8,
) -> i32 {
    if bytes.is_null() || files.is_null() || dirs.is_null() || done.is_null() {
        return ERR_ARGS;
    }
    guard(|| {
        let mut list = SIZINGS.lock().unwrap();
        let Some(pos) = list.iter().position(|(i, _)| *i == id) else { return ERR_ARGS };
        let t = list[pos].1.totals();
        if t.finished {
            list.remove(pos);
        }
        unsafe {
            *bytes = t.bytes;
            *files = t.files;
            *dirs = t.dirs;
            *done = t.finished as u8;
        }
        OK
    })
}

/// Stops adding up a folder and forgets it.
#[unsafe(no_mangle)]
pub extern "C" fn burrow_core_size_cancel(id: u64) {
    let _ = catch_unwind(|| {
        let mut list = SIZINGS.lock().unwrap();
        if let Some(pos) = list.iter().position(|(i, _)| *i == id) {
            list[pos].1.cancel();
            list.remove(pos);
        }
    });
}

// ----- JPEG thumbnails ----------------------------------------------------------------------
pub const ERR_REFUSED: i32 = 4;

/// A JPEG thumbnail (see jpeg.rs): at least `min_side` px on its longer side, upright, as
/// B,G,R,255 pixels in a buffer (free with burrow_core_free) of *width × *height.
/// ERR_REFUSED when the caller should ask Windows instead (not a JPEG, CMYK, a colour
/// profile other than sRGB, damaged, unreadable).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn burrow_core_jpeg_thumb(
    path: *const u8,
    path_len: usize,
    min_side: u32,
    out: *mut *mut u8,
    out_len: *mut usize,
    width: *mut u32,
    height: *mut u32,
) -> i32 {
    if out.is_null() || out_len.is_null() || width.is_null() || height.is_null() {
        return ERR_ARGS;
    }
    guard(|| {
        let Some(p) = (unsafe { input(path, path_len) }) else { return ERR_ARGS };
        let Ok(p) = std::str::from_utf8(p) else { return ERR_ARGS };
        match jpeg::thumbnail(p, min_side.clamp(1, 8192) as u16) {
            Ok(t) => {
                unsafe {
                    *width = t.width;
                    *height = t.height;
                    give(t.bgra, out, out_len);
                }
                OK
            }
            Err(_) => ERR_REFUSED,
        }
    })
}
