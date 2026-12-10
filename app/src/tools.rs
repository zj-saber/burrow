//! The tools (☰ ▸ Tools, and the palette): Bulk rename, Find duplicates, Compare & sync. Each
//! is a window of its own (ui/tools.slint), made when it's opened and dropped when it closes,
//! so nothing of them is loaded or runs otherwise. Their state lives here, apart from the main
//! window's (never inside `with`, so a tool's callback may call `with`).

use slint::ComponentHandle;

use crate::{MainWindow, State};

pub mod compare;
pub mod dupes;
pub mod rename;

/// A menu entry: opens that tool.
pub fn chosen(id: &str) {
    match id {
        "tool_rename" => rename::open(),
        "tool_dupes" => dupes::open(),
        "tool_compare" => compare::open(),
        _ => {}
    }
}

/// The main window's theme choice, for a tool's window.
pub(crate) fn theme(ui: &MainWindow) -> i32 {
    ui.get_theme_choice()
}

/// Shows a tool's window, and drops the tool (`drop`) once that window is closed.
pub(crate) fn show<C: ComponentHandle + 'static>(win: &C, drop: fn()) {
    win.window().on_close_requested(move || {
        crate::files::later(drop);
        slint::CloseRequestResponse::HideWindow
    });
    let _ = win.show();
}

/// The main window closes: so do the tools (or they'd keep Burrow running).
pub fn close_all() {
    rename::close();
    dupes::close();
    compare::close();
}

/// For the probe.
pub fn probe_lines(s: &State) -> String {
    let _ = s;
    rename::probe_lines() + &dupes::probe_lines() + &compare::probe_lines()
}

/// "1.2 MB", for the tools' lists.
pub(crate) fn size(n: u64) -> String {
    crate::folder::human_size(n)
}

/// A folder's files under it (not following links or junctions), with sizes and times.
pub(crate) struct Found {
    pub path: String,
    pub size: u64,
    pub mtime: f64,
}

/// Every file and folder under `root` (folders with size 0), until `stop`. Returns the
/// folders that couldn't be read, with why.
pub(crate) fn walk(root: &str, stop: &std::sync::atomic::AtomicBool, mut each: impl FnMut(Found, bool)) -> Vec<String> {
    let mut failed = vec![];
    use std::os::windows::fs::MetadataExt;
    let mut todo = vec![root.trim_end_matches('\\').to_string() + "\\"];
    while let Some(dir) = todo.pop() {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return failed;
        }
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) => {
                failed.push(format!("{dir}: {e}"));
                continue;
            }
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let path = e.path().to_string_lossy().into_owned();
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
            let link = m.file_attributes() & 0x400 != 0; // FILE_ATTRIBUTE_REPARSE_POINT
            if m.is_dir() {
                if !link {
                    todo.push(path.clone() + "\\");
                }
                each(Found { path, size: 0, mtime }, true);
            } else {
                each(Found { path, size: m.len(), mtime }, false);
            }
        }
    }
    failed
}

/// A file's SHA-256, of its first `limit` bytes (or all of it), until `stop`.
pub(crate) fn hash(path: &str, limit: Option<u64>, stop: &std::sync::atomic::AtomicBool) -> Option<[u8; 32]> {
    use std::io::Read;
    use windows_sys::Win32::Security::Cryptography::*;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h: BCRYPT_HASH_HANDLE = std::ptr::null_mut();
    if unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0) } != 0 {
        return None;
    }
    let mut buf = vec![0u8; 1 << 20];
    let mut left = limit.unwrap_or(u64::MAX);
    let mut ok = true;
    while left > 0 {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            ok = false;
            break;
        }
        let want = (buf.len() as u64).min(left) as usize;
        match f.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => {
                unsafe { BCryptHashData(h, buf.as_ptr(), n as u32, 0) };
                left -= n as u64;
            }
            Err(_) => {
                ok = false;
                break;
            }
        }
    }
    let mut out = [0u8; 32];
    unsafe {
        BCryptFinishHash(h, out.as_mut_ptr(), 32, 0);
        BCryptDestroyHash(h);
    }
    ok.then_some(out)
}

/// The current folder and the selected items (or, with none selected, every item shown).
pub(crate) fn picked(s: &State) -> Vec<(String, bool, f64)> {
    let rows: Vec<usize> = if s.sel.indices().next().is_some() { s.sel.indices().collect() } else { (0..s.view.len()).collect() };
    rows.into_iter().filter_map(|r| s.view.get(r)).map(|&i| (s.entries[i].path(&s.folder), s.entries[i].is_dir, s.entries[i].mtime)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn walk_finds_everything() {
        let d = std::env::temp_dir().join(format!("burrow-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub").join("deeper")).unwrap();
        std::fs::write(d.join("a.bin"), b"a").unwrap();
        std::fs::write(d.join("sub").join("b.bin"), b"bb").unwrap();
        std::fs::write(d.join("sub").join("deeper").join("c.bin"), b"ccc").unwrap();
        let root = d.to_string_lossy().into_owned();
        let mut got = vec![];
        let failed = super::walk(&root, &std::sync::atomic::AtomicBool::new(false), |f, dir| {
            got.push((f.path[root.len() + 1..].to_string(), dir, f.size));
        });
        got.sort();
        let want = [("a.bin", false, 1), ("sub", true, 0), ("sub\\b.bin", false, 2), ("sub\\deeper", true, 0), ("sub\\deeper\\c.bin", false, 3)];
        assert_eq!(got, want.map(|(p, d, s)| (p.to_string(), d, s)));
        assert!(failed.is_empty(), "{failed:?}");
        // stopped before it starts: nothing
        let mut n = 0;
        super::walk(&root, &std::sync::atomic::AtomicBool::new(true), |_, _| n += 1);
        assert_eq!(n, 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
