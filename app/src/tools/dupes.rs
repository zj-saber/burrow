//! Find duplicates (as the Python app's tools/duplicates.py): the files under a folder that
//! have the same contents. Fast in three passes: grouped by size (from the listing), then by
//! the SHA-256 of their first 64 KB, and only files that still match are read in full. Hard
//! links to one file aren't counted as copies. Deleting goes to the Recycle Bin (Ctrl+Z in
//! the main window brings them back) and always leaves at least one copy of each file.
//! Several folders can be searched at once (separated by `;`), and names to skip (Thumbs.db,
//! .git…) are left out, as in the Python app.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{fileops, with, DupeRow, DupesWindow};

/// The Python app's choices: any size, 100 KB, 1 MB, 10 MB, 100 MB and up.
const MIN_SIZES: [u64; 5] = [1, 100 * 1024, 1 << 20, 10 << 20, 100 << 20];
/// What's skipped unless changed (the Python app's).
pub const SKIP: &str = "Thumbs.db; desktop.ini; .git; node_modules";
const HEAD: u64 = 64 * 1024;

/// One file's copies: (path, modified).
pub type Group = (u64, Vec<(String, f64)>);

struct Dupes {
    win: DupesWindow,
    groups: Vec<Group>,
    /// ticked[g][i]: that copy goes when Delete ticked is pressed
    ticked: Vec<Vec<bool>>,
    /// the search under way: stop it, and what it's doing now
    stop: Arc<AtomicBool>,
    doing: Arc<Mutex<String>>,
    timer: slint::Timer,
    token: u64,
}

thread_local! {
    static TOOL: RefCell<Option<Dupes>> = const { RefCell::new(None) };
}

pub fn open() {
    let Some((folder, theme)) = with(|s, ui| (!s.folder.starts_with("::")).then(|| (s.folder.clone(), super::theme(ui)))) else { return };
    close();
    let Ok(win) = DupesWindow::new() else { return };
    win.set_theme_choice(theme);
    win.set_folder(folder.into());
    win.set_skip(SKIP.into());
    win.set_status("Find looks through this folder and the ones in it.".into());
    win.on_find(find);
    win.on_stop(|| TOOL.with_borrow(|t| if let Some(t) = t { t.stop.store(true, Ordering::Relaxed) }));
    win.on_tick(tick);
    win.on_rule_chosen(|r| {
        TOOL.with_borrow_mut(|t| {
            if let Some(t) = t {
                t.ticked = by_rule(&t.groups, r);
            }
        });
        show_rows();
    });
    win.on_delete_ticked(delete_ticked);
    win.on_show(reveal);
    win.on_cancel(close);
    super::show(&win, close);
    TOOL.with_borrow_mut(|t| {
        *t = Some(Dupes { win, groups: vec![], ticked: vec![], stop: Arc::default(), doing: Arc::default(), timer: slint::Timer::default(), token: 0 })
    });
    with(|s, ui| crate::probe(s, ui));
}

pub fn close() {
    if let Some(t) = TOOL.take() {
        let _ = t.win.hide();
        crate::files::later(move || {
            drop(t.win);
            with(|s, ui| crate::probe(s, ui));
        });
        t.stop.store(true, Ordering::Relaxed);
    }
}

/// The volume and file number: two names for one file (hard links) have the same.
fn identity(path: &str) -> Option<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let f = std::fs::File::open(path).ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    (unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) } != 0)
        .then_some((info.dwVolumeSerialNumber, (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64))
}

/// What a search found: the duplicates (biggest waste first), how many files it looked at,
/// and how many it couldn't read.
pub struct Found {
    pub groups: Vec<Group>,
    pub files: u64,
    pub unreadable: u64,
}

/// The folders typed ("C:\\a; D:\\b"), without quotes.
pub fn folders(text: &str) -> Vec<String> {
    text.split(';').map(|p| p.trim().trim_matches('"').trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// The duplicates under `roots` (files of at least `min` bytes, names matching `skip` left
/// out). A file under two of the roots counts once.
pub fn search(roots: &[String], min: u64, skip: &[String], stop: &AtomicBool, doing: &Mutex<String>) -> Found {
    let mut unreadable = 0;
    let say = |t: String| {
        if let Ok(mut d) = doing.lock() {
            *d = t;
        }
    };
    let mut by_size: HashMap<u64, Vec<(String, f64)>> = HashMap::new();
    let mut seen = 0u64;
    let mut listed = std::collections::HashSet::new();
    for root in roots {
        let failed = super::walk(root, skip, stop, |f, dir| {
            if !dir && f.size >= min.max(1) && listed.insert(f.path.to_lowercase()) {
                by_size.entry(f.size).or_default().push((f.path, f.mtime));
            }
            seen += 1;
            if seen % 2000 == 0 {
                say(format!("Looking through the files… {seen}"));
            }
        });
        unreadable += failed.len() as u64;
    }
    let mut out = vec![];
    let candidates: Vec<(u64, Vec<(String, f64)>)> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    let total = candidates.iter().map(|(_, v)| v.len()).sum::<usize>();
    let mut done = 0;
    for (size, files) in candidates {
        if stop.load(Ordering::Relaxed) {
            return Found { groups: vec![], files: seen, unreadable };
        }
        // the first 64 KB, then (for bigger files) all of it
        let mut groups: HashMap<[u8; 32], Vec<(String, f64)>> = HashMap::new();
        for (p, m) in files {
            done += 1;
            if done % 50 == 0 {
                say(format!("Comparing files of the same size… {done} of {total}"));
            }
            match super::hash(&p, Some(HEAD), stop) {
                Some(h) => groups.entry(h).or_default().push((p, m)),
                None => unreadable += 1,
            }
        }
        for (_, same) in groups.into_iter().filter(|(_, v)| v.len() > 1) {
            let same = if size > HEAD {
                let mut full: HashMap<[u8; 32], Vec<(String, f64)>> = HashMap::new();
                for (p, m) in same {
                    match super::hash(&p, None, stop) {
                        Some(h) => full.entry(h).or_default().push((p, m)),
                        None => unreadable += 1,
                    }
                }
                full.into_values().filter(|v| v.len() > 1).collect::<Vec<_>>()
            } else {
                vec![same]
            };
            for mut copies in same {
                // two names for one file are one copy
                let mut ids = std::collections::HashSet::new();
                copies.retain(|(p, _)| identity(p).is_none_or(|id| ids.insert(id)));
                if copies.len() > 1 {
                    copies.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
                    out.push((size, copies));
                }
            }
        }
    }
    out.sort_by_key(|(size, v)| std::cmp::Reverse(size * (v.len() as u64 - 1)));
    Found { groups: out, files: seen, unreadable }
}

/// What's ticked for a rule: all but the oldest (0), the newest (1), the shortest path (2); none (3).
pub fn by_rule(groups: &[Group], rule: i32) -> Vec<Vec<bool>> {
    groups
        .iter()
        .map(|(_, v)| {
            let keep = match rule {
                0 => v.iter().enumerate().min_by(|a, b| a.1 .1.total_cmp(&b.1 .1)).map(|(i, _)| i),
                1 => v.iter().enumerate().max_by(|a, b| a.1 .1.total_cmp(&b.1 .1)).map(|(i, _)| i),
                2 => v.iter().enumerate().min_by_key(|(_, (p, _))| p.len()).map(|(i, _)| i),
                _ => None,
            };
            (0..v.len()).map(|i| rule != 3 && Some(i) != keep).collect()
        })
        .collect()
}

fn find() {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        let roots = folders(&t.win.get_folder());
        if roots.is_empty() || !roots.iter().all(|r| std::path::Path::new(r).is_dir()) {
            t.win.set_status("Choose folders that are there (separate several with ;)".into());
            return;
        }
        let skip = super::patterns(&t.win.get_skip());
        let min = MIN_SIZES[t.win.get_min_size().clamp(0, 4) as usize];
        t.stop.store(true, Ordering::Relaxed);
        t.stop = Arc::default();
        t.token += 1;
        let (stop, doing, token) = (t.stop.clone(), t.doing.clone(), t.token);
        t.groups.clear();
        t.ticked.clear();
        t.win.set_busy(true);
        t.win.set_status("Looking through the files…".into());
        let shown = doing.clone();
        let win = t.win.as_weak();
        t.timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(200), move || {
            if let (Some(w), Ok(d)) = (win.upgrade(), shown.lock()) {
                if !d.is_empty() {
                    w.set_status(d.as_str().into());
                }
            }
        });
        std::thread::spawn(move || {
            let f = search(&roots, min, &skip, &stop, &doing);
            let stopped = stop.load(Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(move || found(token, f, stopped));
        });
    });
    show_rows();
}

fn found(token: u64, f: Found, stopped: bool) {
    let Found { groups, files, unreadable } = f;
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t.as_mut().filter(|t| t.token == token) else { return };
        t.timer.stop();
        t.win.set_busy(false);
        let waste: u64 = groups.iter().map(|(s, v)| s * (v.len() as u64 - 1)).sum();
        let mut text = if stopped {
            "Stopped".to_string()
        } else if groups.is_empty() {
            format!("No duplicates among {}", crate::files::items(files as usize))
        } else {
            format!("{} files with copies, among {} · {} could be freed", groups.len(), crate::files::items(files as usize), super::size(waste))
        };
        if unreadable > 0 {
            text += &format!(" · {} couldn't be read", crate::files::items(unreadable as usize));
        }
        t.win.set_status(SharedString::from(text));
        t.ticked = by_rule(&groups, t.win.get_rule());
        t.groups = groups;
    });
    show_rows();
}

fn show_rows() {
    TOOL.with_borrow(|t| {
        let Some(t) = t else { return };
        let mut rows = vec![];
        for ((size, v), ticks) in t.groups.iter().zip(&t.ticked) {
            rows.push(DupeRow { header: true, text: format!("{} copies · {} each", v.len(), super::size(*size)).into(), ..Default::default() });
            for ((p, m), &on) in v.iter().zip(ticks) {
                rows.push(DupeRow { header: false, text: SharedString::new(), path: p.as_str().into(), date: crate::shell::local_time(*m).into(), ticked: on });
            }
        }
        let (n, bytes) = ticked_total(t);
        t.win.set_rows(ModelRc::new(VecModel::from(rows)));
        t.win.set_summary(SharedString::from(if n == 0 { String::new() } else { format!("{} ticked · {}", crate::files::items(n), super::size(bytes)) }));
        t.win.set_can_delete(n > 0);
    });
    with(|s, ui| crate::probe(s, ui));
}

fn ticked_total(t: &Dupes) -> (usize, u64) {
    t.groups.iter().zip(&t.ticked).fold((0, 0), |(n, b), ((size, _), ticks)| {
        let k = ticks.iter().filter(|x| **x).count();
        (n + k, b + size * k as u64)
    })
}

/// The list's row `row`: (group, copy), or None for a heading.
fn locate(t: &Dupes, row: i32) -> Option<(usize, usize)> {
    let mut r = row.max(0) as usize;
    for (g, (_, v)) in t.groups.iter().enumerate() {
        if r == 0 {
            return None;
        }
        r -= 1;
        if r < v.len() {
            return Some((g, r));
        }
        r -= v.len();
    }
    None
}

fn tick(row: i32, on: bool) {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        if let Some((g, i)) = locate(t, row) {
            t.ticked[g][i] = on;
            // one copy always stays
            if t.ticked[g].iter().all(|x| *x) {
                t.ticked[g][i] = false;
            }
        }
    });
    show_rows();
}

fn delete_ticked() {
    let Some(paths) = TOOL.with_borrow(|t| {
        let t = t.as_ref()?;
        let p: Vec<String> = t.groups.iter().zip(&t.ticked).flat_map(|((_, v), ticks)| v.iter().zip(ticks).filter(|(_, on)| **on).map(|((p, _), _)| p.clone())).collect();
        (!p.is_empty()).then_some(p)
    }) else {
        return;
    };
    let since = crate::undo::filetime_now();
    std::thread::spawn(move || {
        let (code, cancelled) = fileops::delete(&paths, false);
        let gone: Vec<String> = paths.into_iter().filter(|p| !fileops::exists(p)).collect();
        let _ = slint::invoke_from_event_loop(move || {
            TOOL.with_borrow_mut(|t| {
                if let Some(t) = t {
                    let gone_set: std::collections::HashSet<&str> = gone.iter().map(|s| s.as_str()).collect();
                    for (g, (_, v)) in t.groups.iter_mut().enumerate() {
                        let keep: Vec<bool> = v.iter().map(|(p, _)| !gone_set.contains(p.as_str())).collect();
                        let mut i = 0;
                        v.retain(|_| {
                            i += 1;
                            keep[i - 1]
                        });
                        let mut i = 0;
                        t.ticked[g].retain(|_| {
                            i += 1;
                            keep[i - 1]
                        });
                    }
                    let mut g = 0;
                    let alive: Vec<bool> = t.groups.iter().map(|(_, v)| v.len() > 1).collect();
                    t.groups.retain(|_| {
                        g += 1;
                        alive[g - 1]
                    });
                    let mut g = 0;
                    t.ticked.retain(|_| {
                        g += 1;
                        alive[g - 1]
                    });
                    t.win.set_status(SharedString::from(format!("{} to the Recycle Bin", crate::files::items(gone.len()))));
                }
            });
            with(|s, ui| {
                if !gone.is_empty() {
                    crate::undo::record(s, crate::undo::Action::Recycle { paths: gone.clone(), since });
                }
                let text = if code != 0 && !cancelled { format!("Some couldn't be deleted (error {code})") } else { format!("Duplicates: {} to the Recycle Bin", crate::files::items(gone.len())) };
                crate::message(s, ui, text);
            });
            show_rows();
        });
    });
}

/// A double-click: the main window goes to that copy.
fn reveal(row: i32) {
    let Some(path) = TOOL.with_borrow(|t| {
        let t = t.as_ref()?;
        let (g, i) = locate(t, row)?;
        Some(t.groups[g].1[i].0.clone())
    }) else {
        return;
    };
    crate::go_selecting(fileops::parent_of(&path).to_string(), fileops::file_name(&path));
}

pub fn probe_lines() -> String {
    TOOL.with_borrow(|t| match t {
        Some(t) => {
            let (n, _) = ticked_total(t);
            format!("dupes_open=1\ndupes_busy={}\ndupes_groups={}\ndupes_ticked={}\ndupes_status={}\ndupes_folder={}\n", t.win.get_busy() as u8, t.groups.len(), n, t.win.get_status(), t.win.get_folder())
        }
        None => "dupes_open=0\n".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_copies() {
        let d = std::env::temp_dir().join(format!("burrow-dupes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        let big = vec![7u8; 100_000];
        let mut other = big.clone();
        other[99_999] = 8; // same size, same start, different end
        std::fs::write(d.join("a.bin"), &big).unwrap();
        std::fs::write(d.join("sub").join("b.bin"), &big).unwrap();
        std::fs::write(d.join("c.bin"), &other).unwrap();
        std::fs::write(d.join("x.txt"), b"hello").unwrap();
        std::fs::write(d.join("y.txt"), b"hello").unwrap();
        std::fs::write(d.join("z.txt"), b"hellp").unwrap();
        std::fs::hard_link(d.join("x.txt"), d.join("x-link.txt")).unwrap();
        // skipped: a name, and a folder with all it holds
        std::fs::write(d.join("Thumbs.db"), b"hello").unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join(".git").join("copy.bin"), &big).unwrap();
        let root = d.to_string_lossy().to_string();
        let skip = crate::tools::patterns(SKIP);
        // the folder twice (and once inside itself): each file still counts once
        let roots = folders(&format!("{root}; \"{root}\" ; {root}\\sub"));
        assert_eq!(roots.len(), 3);
        let groups = search(&roots, 1, &skip, &AtomicBool::new(false), &Mutex::default()).groups;
        let names: Vec<Vec<String>> = groups.iter().map(|(_, v)| v.iter().map(|(p, _)| fileops::file_name(p).to_string()).collect()).collect();
        assert_eq!(groups.len(), 2, "{names:?}");
        assert_eq!(names[0], ["a.bin", "b.bin"]);
        assert_eq!(names[1].len(), 2); // x (or its link) and y
        let ticks = by_rule(&groups, 0);
        assert!(ticks.iter().all(|t| t.iter().filter(|x| !**x).count() == 1));
        let _ = std::fs::remove_dir_all(&d);
    }
}
