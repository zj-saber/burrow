//! Compare & sync (as the Python app's tools/compare.py): two folders side by side, what's
//! only on one side, newer, or different, and what Sync will do about each. Three ways:
//! update the right (copy what's new or newer), mirror (the right becomes like the left, its
//! extras to the Recycle Bin) and two-way (newer wins, both ways). Any row's action can be
//! changed by clicking it. Times within 2 seconds count as the same (FAT drives keep them
//! that coarsely), and so do times an exact hour apart (FAT's daylight-saving shift) unless
//! contents are compared; "compare contents" reads files of the same size. As in the Python
//! app: links and junctions are left alone, names to skip are left out (kept as
//! `sync_excludes`), a file on one side facing a folder on the other is only shown, a folder
//! on one side only shows its size and files, the last eight folder pairs are kept
//! (`sync_pairs`), and Sync says what it will do and asks before it does it.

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
    /// a file on one side, a folder on the other
    Clash,
}

/// A side's item: folder or file, size, modified.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub dir: bool,
    pub size: u64,
    pub mtime: f64,
    /// for a folder on one side only: the files in it (`size` is theirs)
    pub files: u64,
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
    /// Sync was pressed once: the next press goes ahead
    confirming: bool,
    /// the folder pairs kept (`sync_pairs`): left, right, way
    pairs: Vec<(String, String, i32)>,
}

/// The ways, by the Python app's names (`sync_pairs`).
const WAYS: [&str; 3] = ["update", "mirror", "twoway"];
const SLACK: f64 = 2.0;

thread_local! {
    static TOOL: RefCell<Option<Compare>> = const { RefCell::new(None) };
}

pub fn open() {
    let Some((left, right, theme, skip, pairs)) = with(|s, ui| {
        let right = if s.tabs.len() > 1 { s.tabs[(s.active + 1) % s.tabs.len()].folder.clone() } else { String::new() };
        let pairs = read_pairs(s.settings.value("sync_pairs"));
        (!s.folder.starts_with("::")).then(|| {
            (s.folder.clone(), if right.eq_ignore_ascii_case(&s.folder) { String::new() } else { right }, super::theme(ui), s.settings.string("sync_excludes"), pairs)
        })
    }) else {
        return;
    };
    close();
    let Ok(win) = CompareWindow::new() else { return };
    win.set_theme_choice(theme);
    // no other tab to compare with: the right side this folder was last synced to
    let (right, mode) = match pairs.iter().find(|(l, ..)| l.eq_ignore_ascii_case(&left)) {
        Some((_, r, m)) if right.is_empty() => (r.clone(), *m),
        _ => (right, 0),
    };
    win.set_left(left.into());
    win.set_right(right.into());
    win.set_mode(mode);
    win.set_skip(skip.into());
    win.set_recent(ModelRc::new(VecModel::from(pairs.iter().map(|(l, r, _)| SharedString::from(format!("{l}  ⇄  {r}"))).collect::<Vec<_>>())));
    win.on_recent_chosen(|i| {
        TOOL.with_borrow(|t| {
            if let Some(t) = t
                && let Some((l, r, m)) = t.pairs.get(i.max(0) as usize)
            {
                t.win.set_left(l.as_str().into());
                t.win.set_right(r.as_str().into());
                t.win.set_mode(*m);
            }
        });
        compare_now();
    });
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
                t.confirming = false;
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
    TOOL.with_borrow_mut(|t| *t = Some(Compare { win, rows: vec![], shown: vec![], stop: Arc::default(), token: 0, confirming: false, pairs }));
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

/// The kept folder pairs, as the Python app writes them: [[left, right, "mirror"], …].
fn read_pairs(v: Option<&serde_json::Value>) -> Vec<(String, String, i32)> {
    let Some(serde_json::Value::Array(a)) = v else { return vec![] };
    a.iter()
        .filter_map(|p| {
            let p = p.as_array()?;
            let (l, r) = (p.first()?.as_str()?, p.get(1)?.as_str()?);
            let way = p.get(2).and_then(|m| m.as_str()).and_then(|m| WAYS.iter().position(|w| *w == m)).unwrap_or(0);
            Some((l.to_string(), r.to_string(), way as i32))
        })
        .collect()
}

/// The pairs with this one first (eight at most), in the Python app's form.
fn remembered(pairs: &[(String, String, i32)], left: &str, right: &str, mode: i32) -> Vec<(String, String, i32)> {
    let mut out = vec![(left.to_string(), right.to_string(), mode.clamp(0, 2))];
    out.extend(pairs.iter().filter(|(l, r, _)| !(l.eq_ignore_ascii_case(left) && r.eq_ignore_ascii_case(right))).take(7).cloned());
    out
}

fn pairs_json(pairs: &[(String, String, i32)]) -> serde_json::Value {
    serde_json::Value::Array(pairs.iter().map(|(l, r, m)| serde_json::json!([l, r, WAYS[*m as usize]])).collect())
}

/// What Sync does with a row, for each way (0 update, 1 mirror, 2 two-way).
pub fn default_action(status: Status, mode: i32) -> &'static str {
    use Status::*;
    match (mode, status) {
        (_, Same) | (_, Clash) => "",
        (_, OnlyLeft) | (_, LeftNewer) => "→",
        (1, RightNewer) | (1, Differ) => "→",
        (1, OnlyRight) => "delete →",
        (2, OnlyRight) | (2, RightNewer) => "←",
        _ => "",
    }
}

/// A link or junction (a reparse point): left alone, as the Python app does.
fn is_link(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
}

fn list(dir: &str, skip: &[String]) -> BTreeMap<String, (String, Side)> {
    let mut out = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if super::excluded(&name, skip) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if is_link(&m) {
                continue;
            }
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
            out.insert(name.to_lowercase(), (name, Side { dir: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, mtime, files: 0 }));
        }
    }
    out
}

/// A folder on one side only: the size and number of the files in it.
fn tree_size(dir: &str, skip: &[String], stop: &AtomicBool) -> (u64, u64) {
    let (mut size, mut files) = (0, 0);
    super::walk(dir, skip, stop, |f, is_dir| {
        if !is_dir {
            size += f.size;
            files += 1;
        }
    });
    (size, files)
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
pub fn compare(left: &str, right: &str, content: bool, skip: &[String], stop: &AtomicBool) -> Vec<Row> {
    let mut rows = vec![];
    let mut todo = vec![String::new()];
    while let Some(rel) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return vec![];
        }
        let (l, r) = (list(&join(left, &rel), skip), list(&join(right, &rel), skip));
        let keys: std::collections::BTreeSet<&String> = l.keys().chain(r.keys()).collect();
        for k in keys {
            let (ln, rn) = (l.get(k), r.get(k));
            let name = ln.or(rn).map(|(n, _)| n.as_str()).unwrap_or_default();
            let path = join(&rel, name);
            let (mut ls, mut rs) = (ln.map(|(_, s)| *s), rn.map(|(_, s)| *s));
            let status = match (ls, rs) {
                (Some(a), Some(b)) if a.dir && b.dir => {
                    todo.push(path.clone());
                    continue;
                }
                (Some(_), None) => Status::OnlyLeft,
                (None, Some(_)) => Status::OnlyRight,
                (Some(a), Some(b)) if a.dir != b.dir => Status::Clash,
                (Some(a), Some(b)) => {
                    let gap = (a.mtime - b.mtime).abs();
                    let same_time = gap <= SLACK;
                    // FAT keeps local times: after a daylight-saving change they're an hour out
                    let shifted = !content && (gap - 3600.0).abs() <= SLACK;
                    let same = if content {
                        a.size == b.size && {
                            let no = AtomicBool::new(false);
                            super::hash(&join(left, &path), None, &no) == super::hash(&join(right, &path), None, &no)
                        }
                    } else {
                        a.size == b.size && (same_time || shifted)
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
            for side in [&mut ls, &mut rs] {
                if let Some(s) = side.as_mut().filter(|s| s.dir && matches!(status, Status::OnlyLeft | Status::OnlyRight)) {
                    let (size, files) = tree_size(&join(if status == Status::OnlyLeft { left } else { right }, &path), skip, stop);
                    s.size = size;
                    s.files = files;
                }
            }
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
        t.confirming = false;
        let (stop, token, content, mode) = (t.stop.clone(), t.token, t.win.get_content(), t.win.get_mode());
        let skip_text = t.win.get_skip().to_string();
        let skip = super::patterns(&skip_text);
        t.pairs = remembered(&t.pairs, &left, &right, mode);
        t.win.set_recent(ModelRc::new(VecModel::from(t.pairs.iter().map(|(l, r, _)| SharedString::from(format!("{l}  ⇄  {r}"))).collect::<Vec<_>>())));
        let pairs = pairs_json(&t.pairs);
        crate::files::later(move || {
            with(|s, _| {
                let a = s.settings.set("sync_pairs", pairs.clone());
                let b = s.settings.set("sync_excludes", skip_text.clone());
                if a || b {
                    crate::save_soon(s);
                }
            });
        });
        t.win.set_busy(true);
        t.win.set_status("Comparing…".into());
        std::thread::spawn(move || {
            let mut rows = compare(&left, &right, content, &skip, &stop);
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
        Some(s) if s.dir && s.files > 0 => format!("folder · {} · {} files", super::size(s.size), s.files).into(),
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
        Status::Clash => "file and folder",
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
        t.win.set_summary(SharedString::from(if acts == 0 {
            String::new()
        } else if t.confirming {
            plan_text(&t.rows) + " Sync again to go ahead."
        } else {
            format!("Sync will do {}", crate::files::items(acts))
        }));
        t.win.set_confirming(t.confirming && acts > 0);
        t.win.set_can_sync(acts > 0);
    });
    with(|s, ui| crate::probe(s, ui));
}

/// A click on a row's action: the next one that can be done.
fn cycle(row: i32) {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        let Some(&i) = t.shown.get(row.max(0) as usize) else { return };
        t.confirming = false;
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

/// What Sync will do, said before it does it (as the Python app's question).
pub fn plan_text(rows: &[Row]) -> String {
    let count = |a: &str| rows.iter().filter(|r| r.action == a).count();
    let (to_r, to_l) = (count("→"), count("←"));
    let dels = count("delete →") + count("← delete");
    let replace = rows.iter().filter(|r| (r.action == "→" && r.right.is_some()) || (r.action == "←" && r.left.is_some())).count();
    let mut parts = vec![];
    if to_r > 0 {
        parts.push(format!("copy {} to the right", crate::files::items(to_r)));
    }
    if to_l > 0 {
        parts.push(format!("copy {} to the left", crate::files::items(to_l)));
    }
    if dels > 0 {
        parts.push(format!("{} to the Recycle Bin", crate::files::items(dels)));
    }
    let mut text = parts.join(", ");
    if let Some(first) = text.get(..1) {
        text = first.to_uppercase() + &text[1..];
    }
    if replace > 0 {
        text += &format!(" ({replace} of the copies replace what's there)");
    }
    text + "."
}

/// A file or folder copied over (a folder with all it holds, but no links or junctions);
/// times are kept.
fn copy(from: &str, to: &str) -> Result<(), String> {
    if std::path::Path::new(from).is_dir() {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            if e.metadata().is_ok_and(|m| is_link(&m)) {
                continue;
            }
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
    // the first press says what will happen; the second does it
    let ask = TOOL.with_borrow_mut(|t| {
        let Some(t) = t.as_mut().filter(|t| !t.win.get_busy()) else { return true };
        t.confirming = !t.confirming;
        t.confirming
    });
    if ask {
        show_rows();
        return;
    }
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
            format!("cmp_open=1\ncmp_busy={}\ncmp_confirming={}\ncmp_rows={}\ncmp_status={}\n", t.win.get_busy() as u8, t.confirming as u8, rows.join("|"), t.win.get_status())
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
        std::fs::write(l.join("onlydir").join("a.txt"), b"abc").unwrap();
        std::fs::write(l.join("Thumbs.db"), b"skipped").unwrap();
        std::fs::write(l.join("clash"), b"file").unwrap();
        std::fs::create_dir_all(r.join("clash")).unwrap();
        // an hour apart, same size: FAT's daylight-saving shift
        std::fs::write(l.join("dst.txt"), b"same").unwrap();
        std::fs::write(r.join("dst.txt"), b"same").unwrap();
        let t = std::fs::metadata(l.join("dst.txt")).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(r.join("dst.txt")).unwrap().set_modified(t - std::time::Duration::from_secs(3600)).unwrap();
        // a junction on the left is left alone
        let _ = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(l.join("jn")).arg(l.join("sub")).output();
        let skip = crate::tools::patterns("thumbs.db");
        let rows = compare(&l.to_string_lossy(), &r.to_string_lossy(), false, &skip, &AtomicBool::new(false));
        let got: Vec<(String, Status)> = rows.iter().map(|r| (r.rel.clone(), r.status)).collect();
        assert_eq!(
            got,
            [
                ("clash".into(), Status::Clash),
                ("dst.txt".into(), Status::Same),
                ("newer.txt".into(), Status::LeftNewer),
                ("onlydir".into(), Status::OnlyLeft),
                ("right.txt".into(), Status::OnlyRight),
                ("same.txt".into(), Status::Same),
                ("sub\\left.txt".into(), Status::OnlyLeft),
            ]
        );
        let only = rows.iter().find(|r| r.rel == "onlydir").unwrap().left.unwrap();
        assert_eq!((only.size, only.files), (3, 1));
        assert_eq!(default_action(Status::Clash, 1), "");
        // by contents, the hour apart is read: same bytes, so still the same
        let rows = compare(&l.to_string_lossy(), &r.to_string_lossy(), true, &skip, &AtomicBool::new(false));
        assert_eq!(rows.iter().find(|r| r.rel == "dst.txt").unwrap().status, Status::Same);
        let mut rows = rows;
        for row in &mut rows {
            row.action = default_action(row.status, 1);
        }
        assert_eq!(plan_text(&rows), "Copy 3 items to the right, 1 item to the Recycle Bin (1 of the copies replace what's there).");
        // the kept pairs: newest first, no repeats, eight at most, in the Python app's form
        let mut pairs = vec![];
        for i in 0..10 {
            pairs = remembered(&pairs, &format!("C:\\a{i}"), "D:\\b", i % 3);
        }
        pairs = remembered(&pairs, "c:\\A5", "d:\\B", 1);
        assert_eq!(pairs.len(), 8);
        assert_eq!(pairs.iter().filter(|(l, ..)| l.eq_ignore_ascii_case("c:\\a5")).count(), 1);
        assert_eq!(read_pairs(Some(&pairs_json(&pairs))), pairs);
        assert_eq!(pairs_json(&pairs)[0], serde_json::json!(["c:\\A5", "d:\\B", "mirror"]));
        assert_eq!(default_action(Status::OnlyRight, 1), "delete →");
        assert_eq!(default_action(Status::OnlyRight, 0), "");
        assert_eq!(default_action(Status::RightNewer, 2), "←");
        let _ = std::fs::remove_dir_all(&d);
    }
}
