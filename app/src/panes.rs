//! Split panes, as the Python app's: two panes side by side or stacked, each with tabs of its
//! own (Ctrl+\, Ctrl+Shift+\, ☰ ▸ View, a tab's right-click menu). One pane is live: the
//! address bar, the files, the keys and the menus are its, exactly as with one pane (its tabs
//! are `State::tabs`). The other pane shows its folder as a plain list, kept fresh while it
//! changes, and comes alive when it's clicked or F6 is pressed: the two swap their tabs, so
//! nothing else in the app needs to know there are two. Files dragged onto the other pane go
//! to its folder (or the folder row under the mouse).
//!
//! The panes are kept in the Python app's own `pane_layout` setting (the left or top pane's
//! tabs also in `session_tabs`), so either app opens them as they were left.

use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use slint::{Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{
    Keep, Loaded, MainWindow, PaneRow, Shown, State, Tab, TabData, folder, group, layout, message, probe, session_changed, shell, stash, tab_data, unstash,
    watch, with,
};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Split {
    #[default]
    None,
    /// side by side (Ctrl+\)
    Side,
    /// one above the other (Ctrl+Shift+\)
    Stacked,
}

impl Split {
    fn index(self) -> i32 {
        match self {
            Split::None => 0,
            Split::Side => 1,
            Split::Stacked => 2,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Split::None => "",
            Split::Side => "h",
            Split::Stacked => "v",
        }
    }
}

/// The pane that isn't live: its tabs, each put away as a hidden tab is.
pub struct Other {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub tab_rows: Rc<VecModel<TabData>>,
    rows: Rc<VecModel<PaneRow>>,
    /// row i of its list is entry view[i] of its showing tab
    view: Vec<usize>,
    watcher: Option<(String, watch::Watcher)>,
    refresh_timer: Timer,
    generation: u64,
    /// why its folder couldn't be read ("" when it could)
    error: String,
}

impl Other {
    fn new(tabs: Vec<Tab>, active: usize, paths: Vec<String>) -> Other {
        Other {
            tabs,
            active,
            tab_rows: Rc::new(VecModel::from(paths.iter().map(|p| tab_data(p)).collect::<Vec<_>>())),
            rows: Rc::new(VecModel::default()),
            view: vec![],
            watcher: None,
            refresh_timer: Timer::default(),
            generation: 0,
            error: String::new(),
        }
    }

    fn paths(&self) -> Vec<String> {
        self.tab_rows.iter().map(|t| t.path.to_string()).collect()
    }
}

/// The panes as the window shows them, after any change.
fn show_split(s: &State, ui: &MainWindow) {
    ui.set_split(s.split.index());
    ui.set_live_pane(s.pane as i32);
    match &s.other {
        Some(o) => {
            ui.set_other_tabs(ModelRc::from(o.tab_rows.clone()));
            ui.set_other_rows(ModelRc::from(o.rows.clone()));
            ui.set_other_active(o.active as i32);
        }
        None => {
            ui.set_other_tabs(ModelRc::default());
            ui.set_other_rows(ModelRc::default());
            ui.set_other_folder(SharedString::new());
            ui.set_other_status(SharedString::new());
        }
    }
}

/// Swaps the two panes' tabs: the other pane comes alive (its showing tab as it was put
/// away), the live one is put away and drawn as the other.
fn swap(s: &mut State, ui: &MainWindow) -> Shown {
    stash(s, ui);
    exchange(s, ui)
}

/// ...the same, with the live pane's tab already put away.
fn exchange(s: &mut State, ui: &MainWindow) -> Shown {
    let o = s.other.as_mut().expect("split");
    std::mem::swap(&mut s.tabs, &mut o.tabs);
    std::mem::swap(&mut s.active, &mut o.active);
    let live: Vec<TabData> = s.tab_rows.iter().collect();
    s.tab_rows.set_vec(o.tab_rows.iter().collect::<Vec<_>>());
    o.tab_rows.set_vec(live);
    s.pane ^= 1;
    show_split(s, ui);
    let next = unstash(s, ui);
    show_other(s, ui);
    session_changed(s);
    ui.invoke_focus_list();
    next
}

/// Splits the window (or turns an open split the other way). The new pane, right or below,
/// is live; it shows the same folder, or with `move_current` the showing tab itself (when
/// there are others to leave behind).
pub fn split(dir: Split, move_current: bool) {
    enum Then {
        Nothing,
        Move,
        Show(Shown),
    }
    let then = with(|s, ui| {
        if s.other.is_some() {
            if move_current {
                return Then::Move; // two panes at most: the tab goes to the other one
            }
            if s.split != dir {
                s.split = dir;
                show_split(s, ui);
                session_changed(s);
            } else {
                message(s, ui, "Two panes at most: Ctrl+Alt+M moves a tab to the other one".into());
            }
            probe(s, ui);
            return Then::Nothing;
        }
        let folder = if s.folder.is_empty() { crate::new_tab_path(s) } else { s.folder.clone() };
        let mode = s.grid.mode;
        stash(s, ui);
        let paths: Vec<String> = s.tab_rows.iter().map(|t| t.path.to_string()).collect();
        let (left, left_paths, left_active, live, live_path) = if move_current && s.tabs.len() > 1 {
            let mut tabs = std::mem::take(&mut s.tabs);
            let mut paths = paths;
            let t = tabs.remove(s.active);
            let p = paths.remove(s.active);
            let a = s.active.min(tabs.len() - 1);
            (tabs, paths, a, t, p)
        } else {
            let live = Tab { opening: Some(folder.clone()), mode, ..Tab::default() };
            (std::mem::take(&mut s.tabs), paths, s.active, live, folder)
        };
        s.other = Some(Other::new(left, left_active, left_paths));
        s.tabs = vec![live];
        s.active = 0;
        s.tab_rows.set_vec(vec![tab_data(&live_path)]);
        s.split = dir;
        s.pane = 1;
        show_split(s, ui);
        let next = unstash(s, ui);
        show_other(s, ui);
        session_changed(s);
        ui.invoke_focus_list();
        Then::Show(next)
    });
    match then {
        Then::Nothing => {}
        Then::Move => move_tab(),
        Then::Show(n) => crate::after_shown(n),
    }
}

/// Side by side <-> stacked.
pub fn rotate() {
    let dir = with(|s, _| match s.split {
        Split::Side => Split::Stacked,
        Split::Stacked => Split::Side,
        Split::None => Split::None,
    });
    if dir != Split::None {
        split(dir, false);
    }
}

/// One pane again: the other pane's tabs join the live pane's, after them.
pub fn unsplit() {
    with(|s, ui| {
        let Some(o) = s.other.take() else { return };
        let left = s.pane == 1;
        let paths = o.paths();
        let n = o.tabs.len();
        if left {
            // the other pane was on the left: its tabs come first, as they were on screen
            for (i, (t, p)) in o.tabs.into_iter().zip(paths).enumerate() {
                s.tabs.insert(i, t);
                s.tab_rows.insert(i, tab_data(&p));
            }
            s.active += n;
            ui.set_active_tab(s.active as i32);
        } else {
            for (t, p) in o.tabs.into_iter().zip(paths) {
                s.tabs.push(t);
                s.tab_rows.push(tab_data(&p));
            }
        }
        s.split = Split::None;
        s.pane = 0;
        show_split(s, ui);
        session_changed(s);
        probe(s, ui);
    });
}

/// F6, or a click in the other pane: it comes alive. `tab`: one of its tabs to show;
/// `select`: a name in its list to select.
pub fn activate(tab: Option<usize>, select: Option<String>) -> bool {
    let next = with(|s, ui| {
        let o = s.other.as_mut()?;
        if let Some(i) = tab.filter(|&i| i < o.tabs.len()) {
            o.active = i;
        }
        if let Some(name) = select {
            let t = &mut o.tabs[o.active];
            t.keep = Keep::one(&name);
        }
        Some(swap(s, ui))
    });
    match next {
        Some(n) => {
            crate::after_shown(n);
            true
        }
        None => false,
    }
}

/// Ctrl+Alt+M: the showing tab moves to the other pane (which comes alive with it); without
/// a split, it moves into a new pane on the right.
pub fn move_tab() {
    enum Then {
        Split,
        Join,
        Show(Shown),
    }
    let then = with(|s, ui| {
        if s.other.is_none() {
            return Then::Split;
        }
        if s.tabs.len() == 1 {
            return Then::Join; // its pane would be left empty: one pane again
        }
        stash(s, ui);
        let t = s.tabs.remove(s.active);
        let row = s.tab_rows.row_data(s.active).unwrap_or_default();
        s.tab_rows.remove(s.active);
        s.active = s.active.min(s.tabs.len() - 1);
        let o = s.other.as_mut().expect("split");
        o.tabs.push(t);
        o.tab_rows.push(row);
        o.active = o.tabs.len() - 1;
        // every live tab is put away: the other pane comes alive with the moved one
        Then::Show(exchange(s, ui))
    });
    match then {
        Then::Split => split(Split::Side, true),
        Then::Join => unsplit(),
        Then::Show(n) => crate::after_shown(n),
    }
}

/// The live pane's last tab closed: the pane goes, and the other pane is the window's.
pub fn close_live(s: &mut State, ui: &MainWindow) -> Shown {
    stash(s, ui);
    let o = s.other.take().expect("split");
    s.tab_rows.set_vec(o.tab_rows.iter().collect::<Vec<_>>());
    s.tabs = o.tabs;
    s.active = o.active;
    s.split = Split::None;
    s.pane = 0;
    show_split(s, ui);
    unstash(s, ui)
}

/// A tab of the other pane closed (its ✕ or a middle click); its last tab closes the pane.
pub fn close_other_tab(i: usize) {
    let last = with(|s, ui| {
        let o = s.other.as_mut()?;
        if i >= o.tabs.len() {
            return Some(false);
        }
        if o.tabs.len() == 1 {
            return Some(true);
        }
        if let Some(t) = o.tab_rows.row_data(i) {
            s.closed.push(t.path.to_string());
        }
        let o = s.other.as_mut().expect("split");
        o.tabs.remove(i);
        o.tab_rows.remove(i);
        if o.active >= o.tabs.len() || i < o.active {
            o.active = o.active.saturating_sub(1).min(o.tabs.len() - 1);
        }
        show_split(s, ui);
        show_other(s, ui);
        session_changed(s);
        Some(false)
    });
    if last == Some(true) {
        with(|s, ui| {
            if let Some(o) = s.other.take() {
                s.closed.extend(o.paths());
            }
            s.split = Split::None;
            s.pane = 0;
            show_split(s, ui);
            session_changed(s);
            probe(s, ui);
        });
    }
}

/// Draws the other pane's showing tab: its list, its folder and count; reads its folder if
/// it hasn't been yet (a tab restored at start, or one on its way somewhere).
pub fn show_other(s: &mut State, ui: &MainWindow) {
    let Some(o) = s.other.as_mut() else { return };
    let a = o.active.min(o.tabs.len().saturating_sub(1));
    o.active = a;
    ui.set_other_active(a as i32);
    if let Some(p) = o.tabs[a].opening.clone() {
        o.view.clear();
        o.rows.set_vec(vec![]);
        ui.set_other_folder(p.as_str().into());
        ui.set_other_status("Loading…".into());
        read_other(s, p);
        return;
    }
    // its rows (icons need the state: the entries are lent out meanwhile)
    let entries = std::mem::take(&mut o.tabs[a].entries);
    let needle = o.tabs[a].filter.to_lowercase();
    let folder_path = o.tabs[a].folder.clone();
    let error = o.error.clone();
    let view: Vec<usize> = (0..entries.len()).filter(|&i| folder::matches(&entries[i].name, &needle)).collect();
    let mut rows: Vec<PaneRow> = view
        .iter()
        .enumerate()
        .map(|(row, &i)| {
            let e = &entries[i];
            PaneRow {
                row: row as i32,
                name: e.name.as_str().into(),
                size: if e.is_dir && !e.sized { SharedString::new() } else { folder::human_size(e.size).into() },
                modified: shell::local_time(e.mtime).into(),
                icon: crate::entry_image(s, &folder_path, e, shell::IconSize::Small),
                is_dir: e.is_dir,
                dim: e.attrs & 0x2 != 0,
                ..Default::default()
            }
        })
        .collect();
    // the groups' headings, a line each
    let heads = group::heads(view.iter().map(|&i| entries[i].group.as_ref().map(|g| &g.2)));
    if !heads.is_empty() {
        let mut lines = Vec::with_capacity(rows.len() + heads.len());
        let mut rest = rows.into_iter();
        for h in &heads {
            lines.push(PaneRow { row: -1, head: (&*h.title).into(), head_n: folder::thousands(h.count).into(), ..Default::default() });
            lines.extend(rest.by_ref().take(h.count));
        }
        rows = lines;
    }
    let total = entries.len();
    let o = s.other.as_mut().expect("split");
    o.tabs[a].entries = entries;
    let shown = view.len();
    o.view = view;
    o.rows.set_vec(rows);
    ui.set_other_folder(folder_path.as_str().into());
    let status = if !error.is_empty() {
        error
    } else if needle.is_empty() {
        count(total)
    } else {
        format!("{shown} of {} (filtered)", count(total))
    };
    ui.set_other_status(status.into());
    watch_other(s);
}

fn count(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{} items", folder::thousands(n)) }
}

/// The other pane's folder is watched while it shows; a change reads it again.
fn watch_other(s: &mut State) {
    let Some(o) = s.other.as_mut() else { return };
    let folder = o.tabs[o.active].folder.clone();
    if o.watcher.as_ref().is_some_and(|(w, _)| w.eq_ignore_ascii_case(&folder)) {
        return;
    }
    o.watcher = None;
    if !folder.is_empty() {
        let w = watch::Watcher::new(&folder, || {
            let _ = slint::invoke_from_event_loop(other_changed);
        });
        o.watcher = Some((folder, w));
    }
}

/// Its folder changed: read again, at most every quarter second.
fn other_changed() {
    with(|s, _| {
        let Some(o) = s.other.as_mut() else { return };
        if !o.refresh_timer.running() {
            o.refresh_timer.start(TimerMode::SingleShot, Duration::from_millis(250), || {
                with(|s, _| {
                    let Some(o) = s.other.as_ref() else { return };
                    let p = o.tabs[o.active].folder.clone();
                    if !p.is_empty() {
                        read_other(s, p);
                    }
                })
            });
        }
    });
}

/// Hidden files shown or not, F5: the other pane is read again too.
pub fn refresh(s: &mut State) {
    let Some(o) = s.other.as_ref() else { return };
    let t = &o.tabs[o.active];
    let p = t.opening.clone().unwrap_or_else(|| t.folder.clone());
    if !p.is_empty() {
        read_other(s, p);
    }
}

/// Reads the other pane's folder on a thread; the answer arrives in `other_read`.
fn read_other(s: &mut State, path: String) {
    let hidden = s.show_hidden;
    let (lay, _) = layout::for_folder(&s.settings, &path);
    let Some(o) = s.other.as_mut() else { return };
    let how = layout::sort_in(o.tabs[o.active].mode, lay.sort);
    o.generation += 1;
    let generation = o.generation;
    std::thread::spawn(move || {
        shell::init_com();
        let result = crate::load(&path, hidden, how);
        let _ = slint::invoke_from_event_loop(move || other_read(generation, path, result));
    });
}

fn other_read(generation: u64, path: String, result: Loaded) {
    with(|s, ui| {
        let Some(o) = s.other.as_mut() else { return };
        if o.generation != generation {
            return; // a newer read (or another tab) took over
        }
        let t = &mut o.tabs[o.active];
        let was_opening = t.opening.take();
        if was_opening.is_some() && !t.folder.is_empty() && !t.folder.eq_ignore_ascii_case(&path) {
            let from = std::mem::take(&mut t.folder);
            t.history.visit(&from);
        }
        t.folder = path.clone();
        o.error.clear();
        match result {
            Loaded::Folder(entries, space) => {
                t.entries = entries;
                t.space = space;
            }
            Loaded::Home(_) => {
                t.entries.clear();
                o.error = "Home · click to show your drives".into();
            }
            Loaded::Usage(_) => {
                t.entries.clear();
                o.error = "Disk usage map · click to show it".into();
            }
            Loaded::File | Loaded::Missing => {
                t.entries.clear();
                o.error = format!("{path} isn't there");
            }
            Loaded::Error(e) => {
                t.entries.clear();
                o.error = e;
            }
        }
        show_other(s, ui);
        probe(s, ui);
    });
}

/// Where files dragged to window point (x, y) over the other pane would go: the folder row
/// under the mouse, else its folder. The row (-1: the pane itself) and the folder.
pub fn drop_target(s: &State, ui: &MainWindow, x: f32, y: f32) -> Option<(i32, String)> {
    let o = s.other.as_ref()?;
    let row = ui.invoke_other_drop_row_at(x, y);
    if row < -1 {
        return None;
    }
    let t = &o.tabs[o.active];
    if t.folder.is_empty() || crate::home::is_virtual(&t.folder) || t.opening.is_some() {
        return None;
    }
    let target = match o.view.get(row.max(0) as usize) {
        Some(&i) if row >= 0 && t.entries[i].is_dir => t.entries[i].path(&t.folder),
        _ => return Some((-1, t.folder.clone())),
    };
    Some((row, target))
}

/// The name of row `row` of the other pane's list.
pub fn row_name(s: &State, row: i32) -> Option<String> {
    let o = s.other.as_ref()?;
    let &i = o.view.get(usize::try_from(row).ok()?)?;
    Some(o.tabs[o.active].entries.get(i)?.name.clone())
}

/// For the session: the left or top pane's tabs and its showing tab, and the Python app's
/// `pane_layout` (null with one pane).
pub fn session(s: &State) -> (Vec<String>, usize, Value) {
    let live: Vec<String> = s.tab_rows.iter().map(|t| t.path.to_string()).collect();
    let Some(o) = &s.other else { return (live, s.active, Value::Null) };
    let other = o.paths();
    let (p0, c0, p1, c1) = if s.pane == 0 { (live, s.active, other, o.active) } else { (other, o.active, live, s.active) };
    let layout = json!({ "o": s.split.key(), "c": [ { "tabs": p0, "cur": c0 }, { "tabs": p1, "cur": c1 } ] });
    (p0, c0, layout)
}

/// What `session` keeps, read back: the two panes' tabs and showing tabs, if the window
/// was split (the Python app's layouts can nest more panes: the first two are taken).
pub struct Saved {
    pub split: Split,
    pub first: (Vec<String>, usize),
    pub second: (Vec<String>, usize),
}

pub fn saved(layout: Option<&Value>, restorable: impl Fn(&str) -> bool) -> Option<Saved> {
    let node = layout?;
    let split = match node.get("o").and_then(Value::as_str) {
        Some("v") => Split::Stacked,
        _ => Split::Side,
    };
    let mut leaves = vec![];
    fn walk<'a>(n: &'a Value, out: &mut Vec<&'a Value>) {
        match n.get("c").and_then(Value::as_array) {
            Some(children) => children.iter().for_each(|c| walk(c, out)),
            None => out.push(n),
        }
    }
    node.get("c")?;
    walk(node, &mut leaves);
    let pane = |n: &Value| -> Option<(Vec<String>, usize)> {
        let all: Vec<String> = n.get("tabs")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        let cur = n.get("cur").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
        let keep: Vec<(usize, String)> = all.into_iter().enumerate().filter(|(_, p)| restorable(p)).collect();
        if keep.is_empty() {
            return None;
        }
        let current = keep.iter().position(|(i, _)| *i >= cur).unwrap_or(keep.len() - 1);
        Some((keep.into_iter().map(|(_, p)| p).collect(), current))
    };
    let mut panes = leaves.into_iter().filter_map(pane);
    let first = panes.next()?;
    let second = panes.next()?;
    Some(Saved { split, first, second })
}

/// At start: the second pane, restored (its tabs read when they show).
pub fn restore(s: &mut State, ui: &MainWindow, saved: Saved) {
    let (paths, active) = saved.second;
    let mode = s.grid.mode;
    let tabs = paths.iter().map(|p| Tab { opening: Some(p.clone()), mode, ..Tab::default() }).collect();
    s.other = Some(Other::new(tabs, active, paths));
    s.split = saved.split;
    s.pane = 0;
    show_split(s, ui);
    show_other(s, ui);
}

/// "Two panes at most" and the like, in the status bar.
pub fn tell(text: &str) {
    with(|s, ui| {
        message(s, ui, text.into());
        probe(s, ui);
    });
}

/// For the probe: the split, which side is live, and the other pane's tabs and list.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let Some(o) = &s.other else { return "split=\n".into() };
    let names: Vec<String> = o.rows.iter().filter(|r| r.row >= 0).map(|r| r.name.to_string()).collect();
    format!(
        "split={}\npane={}\nother_tabs={}\nother_active={}\nother_folder={}\nother_names={}\nother_status={}\n",
        s.split.key(),
        s.pane,
        o.paths().join("|"),
        o.active,
        ui.get_other_folder(),
        names.join("|"),
        ui.get_other_status()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_python_layouts() {
        let ok = |p: &str| !p.starts_with("::");
        let v = json!({"o": "v", "sizes": [400, 400], "c": [{"tabs": ["C:\\a", "C:\\b"], "cur": 1}, {"tabs": ["D:\\x"], "cur": 0}]});
        let s = saved(Some(&v), ok).unwrap();
        assert_eq!(s.split, Split::Stacked);
        assert_eq!(s.first, (vec!["C:\\a".to_string(), "C:\\b".to_string()], 1));
        assert_eq!(s.second, (vec!["D:\\x".to_string()], 0));
        // nested (three panes): the first two
        let v = json!({"o": "h", "c": [{"tabs": ["C:\\a"]}, {"o": "v", "c": [{"tabs": ["D:\\x"], "cur": 0}, {"tabs": ["E:\\y"]}]}]});
        let s = saved(Some(&v), ok).unwrap();
        assert_eq!(s.split, Split::Side);
        assert_eq!(s.second.0, ["D:\\x"]);
        // a pane with only places this app can't show is left out: no split
        let v = json!({"o": "h", "c": [{"tabs": ["C:\\a"]}, {"tabs": ["::this-pc"]}]});
        assert!(saved(Some(&v), ok).is_none());
        // the showing tab was left out: the next one shows
        let v = json!({"o": "h", "c": [{"tabs": ["::this-pc", "C:\\a"], "cur": 0}, {"tabs": ["D:\\x"]}]});
        assert_eq!(saved(Some(&v), ok).unwrap().first, (vec!["C:\\a".to_string()], 0));
        assert!(saved(None, ok).is_none());
        assert!(saved(Some(&Value::Null), ok).is_none());
    }
}
