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

/// Bumped whenever an exported signature changes; Python refuses a DLL with another number.
pub const ABI: u32 = 1;

/// Result codes.
pub const OK: i32 = 0;
pub const ERR_ARGS: i32 = 1;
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
