//! Compare & sync (as the Python app's tools/compare.py): two folders side by side, what's
//! only on one side, newer, or different, and what Sync will do about each. Three ways:
//! update the right (copy what's new or newer), mirror (the right becomes like the left, its
//! extras to the Recycle Bin) and two-way (newer wins, both ways). Any row's action can be
//! changed by clicking it. Times within 2 seconds count as the same (FAT drives keep them
//! that coarsely); "compare contents" reads files of the same size.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{fileops, with, CmpRow, CompareWindow};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Same,
    OnlyLeft,
    OnlyRight,
    LeftNewer,
    RightNewer,
    Differ,
}

/// A side's item: folder or file, size, modified.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub dir: bool,
    pub size: u64,
    pub mtime: f64,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub rel: String,
    pub left: Option<Side>,
    pub right: Option<Side>,
    pub status: Status,
    pub action: &'static str,
}

struct Compare {
    win: CompareWindow,
    rows: Vec<Row>,
    /// which of `rows` the list shows (identical ones hidden unless asked)
    shown: Vec<usize>,
    stop: Arc<AtomicBool>,
    token: u64,
}

thread_local! {
    static TOOL: RefCell<Option<Compare>> = const { RefCell::new(None) };
}

pub fn open() {
    let Some((left, right, theme)) = with(|s, ui| {
        let right = if s.tabs.len() > 1 { s.tabs[(s.active + 1) % s.tabs.len()].folder.clone() } else { String::new() };
        (!s.folder.starts_with("::")).then(|| (s.folder.clone(), if right.eq_ignore_ascii_case(&s.folder) { String::new() } else { right }, super::theme(ui)))
    }) else {
        return;
    };
    close();
    let Ok(win) = CompareWindow::new() else { return };
    win.set_theme_choice(theme);
    win.set_left(left.into());
    win.set_right(right.into());
    win.set_status("Compare shows what differs; Sync then does what each row says.".into());
    win.on_compare(compare_now);
    win.on_swap(|| {
        TOOL.with_borrow(|t| {
            if let Some(t) = t {
                let (l, r) = (t.win.get_left(), t.win.get_right());
                t.win.set_left(r);
                t.win.set_right(l);
            }
        });
        compare_now();
    });
    win.on_mode_chosen(|m| {
        TOOL.with_borrow_mut(|t| {
            if let Some(t) = t {
                for r in &mut t.rows {
                    r.action = default_action(r.status, m);
                }
            }
        });
        show_rows();
    });
    win.on_same_toggled(show_rows);
    win.on_cycle(cycle);
    win.on_sync(sync);
    win.on_cancel(close);
    super::show(&win, close);
    TOOL.with_borrow_mut(|t| *t = Some(Compare { win, rows: vec![], shown: vec![], stop: Arc::default(), token: 0 }));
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

/// What Sync does with a row, for each way (0 update, 1 mirror, 2 two-way).
pub fn default_action(status: Status, mode: i32) -> &'static str {
    use Status::*;
    match (mode, status) {
        (_, Same) => "",
        (_, OnlyLeft) | (_, LeftNewer) => "→",
        (1, RightNewer) | (1, Differ) => "→",
        (1, OnlyRight) => "delete →",
        (2, OnlyRight) | (2, RightNewer) => "←",
        _ => "",
    }
}

fn list(dir: &str) -> BTreeMap<String, (String, Side)> {
    let mut out = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
            out.insert(name.to_lowercase(), (name, Side { dir: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, mtime }));
        }
    }
    out
}

fn join(a: &str, b: &str) -> String {
    if b.is_empty() {
        a.to_string()
    } else if a.is_empty() {
        b.to_string()
    } else {
        format!("{}\\{b}", a.trim_end_matches('\\'))
    }
}

/// The two folders compared, every difference (and the identical ones) by path.
pub fn compare(left: &str, right: &str, content: bool, stop: &AtomicBool) -> Vec<Row> {
    let mut rows = vec![];
    let mut todo = vec![String::new()];
    while let Some(rel) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return vec![];
        }
        let (l, r) = (list(&join(left, &rel)), list(&join(right, &rel)));
        let keys: std::collections::BTreeSet<&String> = l.keys().chain(r.keys()).collect();
        for k in keys {
            let (ln, rn) = (l.get(k), r.get(k));
            let name = ln.or(rn).map(|(n, _)| n.as_str()).unwrap_or_default();
            let path = join(&rel, name);
            let (ls, rs) = (ln.map(|(_, s)| *s), rn.map(|(_, s)| *s));
            let status = match (ls, rs) {
                (Some(a), Some(b)) if a.dir && b.dir => {
                    todo.push(path.clone());
                    continue;
                }
                (Some(_), None) => Status::OnlyLeft,
                (None, Some(_)) => Status::OnlyRight,
                (Some(a), Some(b)) if a.dir != b.dir => Status::Differ,
                (Some(a), Some(b)) => {
                    let same_time = (a.mtime - b.mtime).abs() <= 2.0;
                    let same = if content {
                        a.size == b.size && {
                            let no = AtomicBool::new(false);
                            super::hash(&join(left, &path), None, &no) == super::hash(&join(right, &path), None, &no)
                        }
                    } else {
                        a.size == b.size && same_time
                    };
                    if same {
                        Status::Same
                    } else if same_time {
                        Status::Differ
                    } else if a.mtime > b.mtime {
                        Status::LeftNewer
                    } else {
                        Status::RightNewer
                    }
                }
                (None, None) => continue,
            };
            rows.push(Row { rel: path, left: ls, right: rs, status, action: "" });
        }
    }
    rows.sort_by(|a, b| a.rel.to_lowercase().cmp(&b.rel.to_lowercase()));
    rows
}

fn compare_now() {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        let (left, right) = (t.win.get_left().trim().to_string(), t.win.get_right().trim().to_string());
        if left.is_empty() || right.is_empty() || !std::path::Path::new(&left).is_dir() || !std::path::Path::new(&right).is_dir() {
            t.win.set_status("Both sides need a folder that's there".into());
            return;
        }
        if left.eq_ignore_ascii_case(&right) || fileops::is_inside(&left, &right) || fileops::is_inside(&right, &left) {
            t.win.set_status("The folders can't be the same, or one inside the other".into());
            return;
        }
        t.stop.store(true, Ordering::Relaxed);
        t.stop = Arc::default();
        t.token += 1;
        let (stop, token, content, mode) = (t.stop.clone(), t.token, t.win.get_content(), t.win.get_mode());
        t.win.set_busy(true);
        t.win.set_status("Comparing…".into());
        std::thread::spawn(move || {
            let mut rows = compare(&left, &right, content, &stop);
            for r in &mut rows {
                r.action = default_action(r.status, mode);
            }
            let _ = slint::invoke_from_event_loop(move || {
                TOOL.with_borrow_mut(|t| {
                    if let Some(t) = t.as_mut().filter(|t| t.token == token) {
                        t.win.set_busy(false);
                        let differ = rows.iter().filter(|r| r.status != Status::Same).count();
                        t.win.set_status(SharedString::from(if differ == 0 { "The folders are the same".to_string() } else { format!("{} differ", crate::files::items(differ)) }));
                        t.rows = rows;
                    }
                });
                show_rows();
            });
        });
    });
}

fn side(s: Option<Side>) -> SharedString {
    match s {
        None => SharedString::new(),
        Some(s) if s.dir => "folder".into(),
        Some(s) => format!("{} · {}", super::size(s.size), crate::shell::local_time(s.mtime)).into(),
    }
}

fn status_text(s: Status) -> &'static str {
    match s {
        Status::Same => "same",
        Status::OnlyLeft => "only left",
        Status::OnlyRight => "only right",
        Status::LeftNewer => "left newer",
        Status::RightNewer => "right newer",
        Status::Differ => "differ",
    }
}

fn show_rows() {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        let same = t.win.get_show_same();
        t.shown = (0..t.rows.len()).filter(|&i| same || t.rows[i].status != Status::Same).collect();
        let rows: Vec<CmpRow> = t
            .shown
            .iter()
            .map(|&i| {
                let r = &t.rows[i];
                CmpRow { rel: r.rel.as_str().into(), left: side(r.left), right: side(r.right), status: status_text(r.status).into(), action: r.action.into() }
            })
            .collect();
        let acts = t.rows.iter().filter(|r| !r.action.is_empty()).count();
        t.win.set_rows(ModelRc::new(VecModel::from(rows)));
        t.win.set_summary(SharedString::from(if acts == 0 { String::new() } else { format!("Sync will do {}", crate::files::items(acts)) }));
        t.win.set_can_sync(acts > 0);
    });
    with(|s, ui| crate::probe(s, ui));
}

/// A click on a row's action: the next one that can be done.
fn cycle(row: i32) {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        let Some(&i) = t.shown.get(row.max(0) as usize) else { return };
        let r = &mut t.rows[i];
        let mut choices = vec![""];
        if r.left.is_some() {
            choices.push("→");
        }
        if r.right.is_some() {
            choices.push("←");
        }
        if r.left.is_none() {
            choices.push("delete →");
        }
        if r.right.is_none() {
            choices.push("← delete");
        }
        let at = choices.iter().position(|c| *c == r.action).unwrap_or(0);
        r.action = choices[(at + 1) % choices.len()];
    });
    show_rows();
}

/// A file or folder copied over (a folder with all it holds); times are kept.
fn copy(from: &str, to: &str) -> Result<(), String> {
    if std::path::Path::new(from).is_dir() {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            copy(&join(from, &n), &join(to, &n))?;
        }
        Ok(())
    } else {
        if let Some(p) = std::path::Path::new(to).parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", fileops::file_name(from)))
    }
}

fn sync() {
    let Some((left, right, plan)) = TOOL.with_borrow(|t| {
        let t = t.as_ref().filter(|t| !t.win.get_busy())?;
        let plan: Vec<(String, &'static str)> = t.rows.iter().filter(|r| !r.action.is_empty()).map(|r| (r.rel.clone(), r.action)).collect();
        (!plan.is_empty()).then(|| (t.win.get_left().trim().to_string(), t.win.get_right().trim().to_string(), plan))
    }) else {
        return;
    };
    TOOL.with_borrow(|t| {
        if let Some(t) = t {
            t.win.set_busy(true);
            t.win.set_status("Syncing…".into());
        }
    });
    let since = crate::undo::filetime_now();
    std::thread::spawn(move || {
        let (mut copied, mut errors, mut bin) = (0, vec![], vec![]);
        for (rel, action) in plan {
            let (l, r) = (join(&left, &rel), join(&right, &rel));
            match action {
                "→" | "←" => {
                    let (from, to) = if action == "→" { (&l, &r) } else { (&r, &l) };
                    // a folder in the way of a file (or the other way) goes first
                    if fileops::exists(to) && std::path::Path::new(to).is_dir() != std::path::Path::new(from).is_dir() {
                        bin.push(to.clone());
                        let _ = fileops::delete(std::slice::from_ref(to), false);
                    }
                    match copy(from, to) {
                        Ok(()) => copied += 1,
                        Err(e) => errors.push(e),
                    }
                }
                "delete →" => bin.push(r),
                "← delete" => bin.push(l),
                _ => {}
            }
        }
        let deleting: Vec<String> = bin.iter().filter(|p| fileops::exists(p)).cloned().collect();
        if !deleting.is_empty() {
            let _ = fileops::delete(&deleting, false);
        }
        let gone: Vec<String> = bin.into_iter().filter(|p| !fileops::exists(p)).collect();
        let _ = slint::invoke_from_event_loop(move || {
            let mut text = format!("Synced: {} copied", crate::files::items(copied));
            if !gone.is_empty() {
                text += &format!(", {} to the Recycle Bin", crate::files::items(gone.len()));
            }
            if let Some(e) = errors.first() {
                text += &format!("; {} failed ({e})", errors.len());
            }
            with(|s, ui| {
                if !gone.is_empty() {
                    crate::undo::record(s, crate::undo::Action::Recycle { paths: gone.clone(), since });
                }
                crate::message(s, ui, text.clone());
            });
            TOOL.with_borrow(|t| {
                if let Some(t) = t {
                    t.win.set_busy(false);
                }
            });
            compare_now();
            TOOL.with_borrow(|t| {
                if let Some(t) = t {
                    t.win.set_status(SharedString::from(text));
                }
            });
        });
    });
}

pub fn probe_lines() -> String {
    TOOL.with_borrow(|t| match t {
        Some(t) => {
            let rows: Vec<String> = t.rows.iter().filter(|r| r.status != Status::Same).take(8).map(|r| format!("{}:{}:{}", r.rel, status_text(r.status), r.action)).collect();
            format!("cmp_open=1\ncmp_busy={}\ncmp_rows={}\ncmp_status={}\n", t.win.get_busy() as u8, rows.join("|"), t.win.get_status())
        }
        None => "cmp_open=0\n".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences() {
        let d = std::env::temp_dir().join(format!("burrow-cmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (l, r) = (d.join("L"), d.join("R"));
        for p in [l.join("sub"), r.join("sub"), l.join("onlydir")] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(l.join("same.txt"), b"x").unwrap();
        std::fs::copy(l.join("same.txt"), r.join("same.txt")).unwrap();
        std::fs::write(l.join("sub").join("left.txt"), b"l").unwrap();
        std::fs::write(r.join("right.txt"), b"r").unwrap();
        std::fs::write(r.join("newer.txt"), b"old").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(r.join("newer.txt")).unwrap().set_modified(old).unwrap();
        std::fs::write(l.join("newer.txt"), b"new!").unwrap();
        let rows = compare(&l.to_string_lossy(), &r.to_string_lossy(), false, &AtomicBool::new(false));
        let got: Vec<(String, Status)> = rows.iter().map(|r| (r.rel.clone(), r.status)).collect();
        assert_eq!(
            got,
            [
                ("newer.txt".into(), Status::LeftNewer),
                ("onlydir".into(), Status::OnlyLeft),
                ("right.txt".into(), Status::OnlyRight),
                ("same.txt".into(), Status::Same),
                ("sub\\left.txt".into(), Status::OnlyLeft),
            ]
        );
        assert_eq!(default_action(Status::OnlyRight, 1), "delete →");
        assert_eq!(default_action(Status::OnlyRight, 0), "");
        assert_eq!(default_action(Status::RightNewer, 2), "←");
        let _ = std::fs::remove_dir_all(&d);
    }
}
