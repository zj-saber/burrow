//! Files on the clipboard, in Explorer's own formats (CF_HDROP and "Preferred DropEffect"),
//! so Copy in Burrow and Paste in Explorer work, and the other way round.
//!
//! Tests set BURROW_TEST_CLIPBOARD=<file>: the app then keeps its clipboard in that file and
//! never touches the real one (which is shared with your desktop, even from an invisible one).

use std::cell::Cell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Ole::CF_HDROP;
use windows_sys::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE};

use crate::shell::wide;

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;
const DROPEFFECT_LINK: u32 = 4;

/// CF_HDROP's bytes: a DROPFILES header, then each path in UTF-16 ending in a NUL, then a
/// final NUL.
pub fn encode_hdrop(paths: &[String]) -> Vec<u8> {
    let header = size_of::<DROPFILES>();
    let mut out = vec![0u8; header];
    out[0..4].copy_from_slice(&(header as u32).to_le_bytes()); // pFiles
    out[header - 4..header].copy_from_slice(&1u32.to_le_bytes()); // fWide
    for p in paths {
        for u in p.encode_utf16().chain([0]) {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    out.extend_from_slice(&[0, 0]);
    out
}

fn test_file() -> Option<String> {
    std::env::var("BURROW_TEST_CLIPBOARD").ok().filter(|f| !f.is_empty())
}

thread_local! {
    static OWNER: Cell<HWND> = const { Cell::new(null_mut()) };
}

/// A hidden window to own what we put on the clipboard (Windows wants one).
fn owner() -> HWND {
    OWNER.with(|o| {
        if o.get().is_null() {
            let class = wide("STATIC");
            let h = unsafe { CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null()) };
            o.set(h);
        }
        o.get()
    })
}

fn open() -> bool {
    // another program may have it open for a moment
    for _ in 0..10 {
        if unsafe { OpenClipboard(owner()) } != 0 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    false
}

unsafe fn put(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if h.is_null() {
            return false;
        }
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            GlobalFree(h);
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        GlobalUnlock(h);
        if SetClipboardData(format, h).is_null() {
            GlobalFree(h); // still ours
            return false;
        }
        true
    }
}

/// Puts files on the clipboard to copy, or to move (cut).
pub fn set_files(paths: &[String], cut: bool) -> bool {
    if let Some(f) = test_file() {
        return std::fs::write(f, format!("{}\n{}", if cut { "cut" } else { "copy" }, paths.join("\n"))).is_ok();
    }
    if !open() {
        return false;
    }
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
    let name = wide("Preferred DropEffect");
    let ok = unsafe {
        EmptyClipboard();
        let fmt = RegisterClipboardFormatW(name.as_ptr());
        put(CF_HDROP as u32, &encode_hdrop(paths)) && put(fmt, &effect.to_le_bytes())
    };
    unsafe { CloseClipboard() };
    ok
}

/// Reads the paths of a CF_HDROP block.
pub(crate) unsafe fn read_hdrop(h: HDROP) -> Vec<String> {
    unsafe {
        let n = DragQueryFileW(h, u32::MAX, null_mut(), 0);
        (0..n)
            .filter_map(|i| {
                let len = DragQueryFileW(h, i, null_mut(), 0) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(h, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                (got > 0).then(|| String::from_utf16_lossy(&buf[..got]))
            })
            .collect()
    }
}

/// The files on the clipboard, and whether they were cut (to be moved).
pub fn files() -> (Vec<String>, bool) {
    if let Some(f) = test_file() {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        let mut lines = text.lines();
        let cut = lines.next() == Some("cut");
        return (lines.filter(|l| !l.is_empty()).map(str::to_string).collect(), cut);
    }
    if unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) } == 0 || !open() {
        return (vec![], false);
    }
    let name = wide("Preferred DropEffect");
    let result = unsafe {
        let paths = {
            let h = GetClipboardData(CF_HDROP as u32);
            if h.is_null() { vec![] } else { read_hdrop(h as HDROP) }
        };
        let fmt = RegisterClipboardFormatW(name.as_ptr());
        let mut cut = false;
        let h = GetClipboardData(fmt);
        if !h.is_null() && GlobalSize(h as HGLOBAL) >= 4 {
            let p = GlobalLock(h as HGLOBAL) as *const u8;
            if !p.is_null() {
                let mut b = [0u8; 4];
                std::ptr::copy_nonoverlapping(p, b.as_mut_ptr(), 4);
                cut = u32::from_le_bytes(b) & DROPEFFECT_MOVE != 0;
                GlobalUnlock(h as HGLOBAL);
            }
        }
        (paths, cut)
    };
    unsafe { CloseClipboard() };
    result
}

/// Puts text on the clipboard (Copy path).
pub fn set_text(text: &str) -> bool {
    if let Some(f) = test_file() {
        return std::fs::write(f, format!("text\n{text}")).is_ok();
    }
    if !open() {
        return false;
    }
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
    const CF_UNICODETEXT: u32 = 13;
    let ok = unsafe {
        EmptyClipboard();
        put(CF_UNICODETEXT, &bytes)
    };
    unsafe { CloseClipboard() };
    ok
}

/// The text on the clipboard, if any (a checksum copied from a download page).
pub fn text() -> Option<String> {
    if let Some(f) = test_file() {
        let t = std::fs::read_to_string(f).ok()?;
        return t.strip_prefix("text\n").map(str::to_string);
    }
    const CF_UNICODETEXT: u32 = 13;
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 || !open() {
        return None;
    }
    let text = unsafe {
        let h = GetClipboardData(CF_UNICODETEXT);
        let p = if h.is_null() { null_mut() } else { GlobalLock(h as HGLOBAL) as *const u16 };
        if p.is_null() {
            None
        } else {
            // only a short text can be a checksum: read at most 300 characters
            let max = (GlobalSize(h as HGLOBAL) / 2).min(300);
            let mut n = 0;
            while n < max && *p.add(n) != 0 {
                n += 1;
            }
            let t = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            GlobalUnlock(h as HGLOBAL);
            Some(t)
        }
    };
    unsafe { CloseClipboard() };
    text
}

/// Whether there are files to paste (without opening the clipboard).
pub fn has_files() -> bool {
    if let Some(f) = test_file() {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        let mut lines = text.lines();
        return matches!(lines.next(), Some("copy" | "cut")) && lines.any(|l| !l.is_empty());
    }
    unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) != 0 }
}

/// After a cut-and-paste: the files have moved, so they leave the clipboard (as in Explorer).
pub fn clear() {
    if let Some(f) = test_file() {
        let _ = std::fs::write(f, "");
        return;
    }
    if open() {
        unsafe {
            EmptyClipboard();
            CloseClipboard();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows itself reads what we'd put on the clipboard (without touching the clipboard).
    #[test]
    fn windows_reads_our_file_list() {
        let paths = vec!["C:\\a b\\notes.txt".to_string(), "D:\\Ünïcode folder".to_string(), "\\\\pc\\share\\x".to_string()];
        let bytes = encode_hdrop(&paths);
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let p = GlobalLock(h) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            GlobalUnlock(h);
            assert_eq!(read_hdrop(h as HDROP), paths);
            GlobalFree(h);
        }
    }
}
