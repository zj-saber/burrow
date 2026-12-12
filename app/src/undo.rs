//! Ctrl+Z (Edit ▸ Undo): takes back what Burrow last did to files, one step at a time, as
//! far back as this session goes: a rename, a move or copy by Burrow's own copier, a delete to
//! the Recycle Bin, a new folder or file. Nothing that replaced a file is undone (what it
//! replaced is gone), and TeraCopy's work isn't Burrow's to know.
//!
//! A delete comes back out of the Recycle Bin the way Explorer's Restore does: each drive's
//! bin keeps, next to the item ($R…), a small record of where it came from ($I…).

use std::path::{Path, PathBuf};

use crate::fileops::{self, Mode, Step};
use crate::{files, with, MainWindow, State};

/// Set by the tests: a folder that stands in for the Recycle Bin (yours is never touched).
pub const TEST_BIN: &str = "BURROW_TEST_RECYCLE";
const MOST: usize = 100;

pub enum Action {
    Rename { folder: String, old: String, new: String },
    /// Bulk rename: (old path, new path)
    Renames(Vec<(String, String)>),
    /// (where it was, where it went)
    Move(Vec<(String, String)>),
    /// the copies made
    Copy(Vec<String>),
    /// deleted to the Recycle Bin, at (FILETIME) or after `since`
    Recycle { paths: Vec<String>, since: u64 },
    /// a new folder or file
    Create(String),
}

#[derive(Default)]
pub struct Undos {
    done: Vec<Action>,
}

pub fn record(s: &mut State, a: Action) {
    // color tags follow what Burrow renamed or moved
    match &a {
        Action::Rename { folder, old, new } => {
            crate::tags::moved(&[(burrow_core::walk::join(folder, old), burrow_core::walk::join(folder, new))]);
        }
        Action::Renames(v) | Action::Move(v) => crate::tags::moved(v),
        _ => {}
    }
    if s.undos.done.len() >= MOST {
        s.undos.done.remove(0);
    }
    s.undos.done.push(a);
}

/// A finished copy or move by Burrow's copier: what it made new (never what it replaced).
pub fn record_job(s: &mut State, moving: bool, done: Vec<Step>) {
    let made: Vec<(String, String)> = done.into_iter().filter(|st| st.mode == Mode::New).map(|st| (st.src, st.dst)).collect();
    if made.is_empty() {
        return;
    }
    if !moving {
        crate::tags::copied(&made); // a copy keeps the tags (a move: record does it)
    }
    record(s, if moving { Action::Move(made) } else { Action::Copy(made.into_iter().map(|(_, d)| d).collect()) });
}

/// For the Edit menu: "Undo rename", or None when there's nothing to undo.
pub fn label(s: &State) -> Option<String> {
    Some(match s.undos.done.last()? {
        Action::Rename { .. } => "Undo rename".into(),
        Action::Renames(v) => format!("Undo rename ({})", files::items(v.len())),
        Action::Move(v) => format!("Undo move ({})", files::items(v.len())),
        Action::Copy(v) => format!("Undo copy ({})", files::items(v.len())),
        Action::Recycle { paths, .. } => format!("Undo delete ({})", files::items(paths.len())),
        Action::Create(p) => format!("Undo new “{}”", fileops::file_name(p)),
    })
}

/// Ctrl+Z.
pub fn undo_last() {
    let Some(a) = with(|s, ui| {
        let a = s.undos.done.pop();
        if a.is_none() {
            crate::message(s, ui, "Nothing to undo".into());
            crate::probe(s, ui);
        }
        a
    }) else {
        return;
    };
    match a {
        Action::Copy(made) => {
            // the copies go to the Recycle Bin (as in Explorer), and can come back from there
            let made: Vec<String> = made.into_iter().filter(|p| fileops::exists(p)).collect();
            files::recycle_quietly(made, "Undone: the copy".into());
        }
        Action::Create(p) => {
            if is_empty(&p) {
                files::recycle_quietly(vec![p], "Undone: the new item".into());
            } else {
                done(format!("Not undone: “{}” isn't empty any more", fileops::file_name(&p)));
            }
        }
        Action::Move(pairs) => {
            // back where each came from, by the copier (another drive takes copying)
            let steps: Vec<Step> = pairs
                .into_iter()
                .rev()
                .filter(|(src, dst)| fileops::exists(dst) && !fileops::exists(src))
                .map(|(src, dst)| Step { src: dst, dst: src, mode: Mode::New })
                .collect();
            crate::tags::moved(&steps.iter().map(|st| (st.src.clone(), st.dst.clone())).collect::<Vec<_>>());
            if steps.is_empty() {
                done("Not undone: those items have moved on, or something took their place".into());
            } else {
                files::start_job_unrecorded(steps, true);
            }
        }
        Action::Rename { folder, old, new } => {
            std::thread::spawn(move || {
                let r = fileops::rename(&folder, &new, &old);
                let _ = slint::invoke_from_event_loop(move || match r {
                    Ok(()) => {
                        crate::tags::moved(&[(burrow_core::walk::join(&folder, &new), burrow_core::walk::join(&folder, &old))]);
                        done(format!("Undone: “{new}” is “{old}” again"));
                        reload_if_here(&folder, &old);
                    }
                    Err(why) => done(format!("Not undone: {why}")),
                });
            });
        }
        Action::Renames(pairs) => {
            let back: Vec<(String, String)> = pairs.iter().filter(|(o, n)| fileops::exists(n) && (!fileops::exists(o) || o.eq_ignore_ascii_case(n))).map(|(o, n)| (n.clone(), o.clone())).collect();
            let errors = fileops::rename_all(&back);
            crate::tags::moved(&back);
            let first = back.first().map(|(_, o)| o.clone());
            if errors.is_empty() && back.len() == pairs.len() {
                done(format!("Undone: {} have their old names again", files::items(back.len())));
            } else {
                done(format!("Undone for {}; {} not", files::items(back.len() - errors.len()), files::items(pairs.len() - back.len() + errors.len())));
            }
            if let Some(p) = first {
                reload_if_here(fileops::parent_of(&p), fileops::file_name(&p));
            }
        }
        Action::Recycle { paths, since } => {
            std::thread::spawn(move || {
                let left = restore(&paths, since);
                let back = paths.len() - left.len();
                let first = paths.iter().find(|p| !left.contains(p)).cloned();
                let _ = slint::invoke_from_event_loop(move || {
                    if left.is_empty() {
                        done(format!("Undone: {} back from the Recycle Bin", files::items(back)));
                    } else {
                        done(format!("{} back; {} not found in the Recycle Bin (or something's in its place)", files::items(back), files::items(left.len())));
                    }
                    if let Some(p) = first {
                        reload_if_here(fileops::parent_of(&p), fileops::file_name(&p));
                    }
                });
            });
        }
    }
}

fn done(text: String) {
    with(|s, ui| {
        crate::message(s, ui, text);
        crate::probe(s, ui);
    })
}

fn reload_if_here(folder: &str, select: &str) {
    if with(|s, _| s.folder.eq_ignore_ascii_case(folder)) {
        crate::refresh_selecting(folder.to_string(), select);
    }
}

fn is_empty(p: &str) -> bool {
    let path = Path::new(p);
    if path.is_dir() {
        std::fs::read_dir(path).map(|mut d| d.next().is_none()).unwrap_or(false)
    } else {
        std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(false)
    }
}

// ----- the Recycle Bin's records

/// Now, as Windows counts time (100 ns since 1601).
pub fn filetime_now() -> u64 {
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    unix.as_nanos() as u64 / 100 + 116_444_736_000_000_000
}

/// A $I record (Windows 10 and later: version 2): size, when, and where the item was.
pub fn record_bytes(path: &str, size: u64, when: u64) -> Vec<u8> {
    let w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let mut b = Vec::with_capacity(28 + w.len() * 2);
    b.extend(2u64.to_le_bytes());
    b.extend(size.to_le_bytes());
    b.extend(when.to_le_bytes());
    b.extend((w.len() as u32).to_le_bytes());
    for c in w {
        b.extend(c.to_le_bytes());
    }
    b
}

/// When it was deleted, and from where (versions 1 and 2).
pub fn parse_record(b: &[u8]) -> Option<(u64, String)> {
    let u64_at = |i: usize| Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?));
    let when = u64_at(16)?;
    let (start, chars) = match u64_at(0)? {
        1 => (24, 260),
        2 => (28, u32::from_le_bytes(b.get(24..28)?.try_into().ok()?) as usize),
        _ => return None,
    };
    let raw = b.get(start..start + chars * 2)?;
    let w: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    Some((when, String::from_utf16(&w).ok()?))
}

/// The bins a path's drive keeps (yours: the others' can't be read).
fn bins(path: &str) -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os(TEST_BIN) {
        return vec![PathBuf::from(dir)];
    }
    let b = path.as_bytes();
    if b.len() < 3 || b[1] != b':' {
        return vec![]; // a share's deletes are for good
    }
    let root = PathBuf::from(format!("{}:\\$Recycle.Bin", &path[..1]));
    std::fs::read_dir(root).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
}

/// Puts each path back from the Recycle Bin (the latest delete of it since `since`, give or
/// take a few seconds); returns those it couldn't.
pub fn restore(paths: &[String], since: u64) -> Vec<String> {
    let mut left = vec![];
    for p in paths {
        if fileops::exists(p) || !restore_one(p, since.saturating_sub(5 * 10_000_000)) {
            left.push(p.clone());
        }
    }
    left
}

fn restore_one(path: &str, since: u64) -> bool {
    let mut best: Option<(u64, PathBuf)> = None;
    for bin in bins(path) {
        let Ok(dir) = std::fs::read_dir(&bin) else { continue };
        for f in dir.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if !name.starts_with("$I") {
                continue;
            }
            let Ok(bytes) = std::fs::read(f.path()) else { continue };
            let Some((when, from)) = parse_record(&bytes) else { continue };
            if when >= since && from.eq_ignore_ascii_case(path) && best.as_ref().is_none_or(|(w, _)| when > *w) {
                best = Some((when, f.path()));
            }
        }
    }
    let Some((_, info)) = best else { return false };
    let name = info.file_name().unwrap().to_string_lossy().replacen("$I", "$R", 1);
    let item = info.with_file_name(name);
    if std::fs::rename(&item, path).is_err() {
        return false;
    }
    let _ = std::fs::remove_file(&info);
    true
}

/// Tests only: "deletes" into the stand-in bin, writing records as Windows does.
pub fn test_recycle(bin: &str, paths: &[String]) {
    let _ = std::fs::create_dir_all(bin);
    for (n, p) in paths.iter().enumerate() {
        let ext = Path::new(p).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let id = format!("{:06X}", (filetime_now() / 10_000 + n as u64) % 0xFF_FFFF);
        let item = Path::new(bin).join(format!("$R{id}{ext}"));
        if std::fs::rename(p, &item).is_ok() {
            let _ = std::fs::write(Path::new(bin).join(format!("$I{id}{ext}")), record_bytes(p, 0, filetime_now()));
        }
    }
}

/// For the probe: how many steps can be undone, and the next one.
pub fn probe_lines(s: &State, _ui: &MainWindow) -> String {
    format!("undo={}\nundo_next={}\n", s.undos.done.len(), label(s).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_read_back() {
        let b = record_bytes(r"C:\Users\me\Ünïcode folder\notes.txt", 1234, 133_000_000_000_000_000);
        assert_eq!(parse_record(&b), Some((133_000_000_000_000_000, r"C:\Users\me\Ünïcode folder\notes.txt".to_string())));
        // version 1: the path in a fixed 260 characters
        let mut v1 = vec![];
        v1.extend(1u64.to_le_bytes());
        v1.extend(0u64.to_le_bytes());
        v1.extend(7u64.to_le_bytes());
        let mut w: Vec<u16> = r"D:\a.txt".encode_utf16().collect();
        w.resize(260, 0);
        for c in w {
            v1.extend(c.to_le_bytes());
        }
        assert_eq!(parse_record(&v1), Some((7, r"D:\a.txt".to_string())));
        assert_eq!(parse_record(&[0; 10]), None);
    }

    #[test]
    fn restores_from_a_bin() {
        let dir = std::env::temp_dir().join(format!("burrow-undo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let orig = dir.join("gone.txt").to_string_lossy().to_string();
        std::fs::write(&orig, "x").unwrap();
        let since = filetime_now();
        unsafe { std::env::set_var(TEST_BIN, &bin) };
        test_recycle(&bin.to_string_lossy(), std::slice::from_ref(&orig));
        assert!(!Path::new(&orig).exists());
        assert_eq!(restore(std::slice::from_ref(&orig), since), Vec::<String>::new());
        assert_eq!(std::fs::read_to_string(&orig).unwrap(), "x");
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 0);
        unsafe { std::env::remove_var(TEST_BIN) };
        let _ = std::fs::remove_dir_all(&dir);
    }
}
