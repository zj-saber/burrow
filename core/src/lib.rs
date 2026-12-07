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

pub mod listing;

/// Bumped whenever an exported signature changes; Python refuses a DLL with another number.
pub const ABI: u32 = 2;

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
