//! Column layouts: which columns the list shows, in what order and how wide, and how it
//! sorts (by which column, which way, folders on top or mixed in). The same JSON as the
//! Python app's: one shared layout ("view") that every folder uses, and folders that have
//! their own ("folder_layouts", keyed by the lower-case path).
//!
//! The header: a click sorts, dragging a column's right edge resizes it, dragging a column
//! moves it, a right-click shows its menu (the columns, Folders first, Fit columns to
//! content, and where the layout is kept). Name is always first and takes the room left.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use super::*;
use crate::folder::{CLOUD_BITS, Sort};
use crate::grid::Mode;
use crate::group::Group;

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// the columns shown, in order (Name among them)
    pub columns: Vec<Column>,
    /// every column's width (logical px), shown or not
    pub widths: [i64; 13],
    pub sort: Sort,
    /// a saved view's List, Thumbnails, River or Columns (part 8.10b)
    pub mode: Option<String>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout::from_json(None)
    }
}

impl Layout {
    /// A complete, valid layout from whatever was saved (unknown columns dropped, Name
    /// added if missing), as the Python app's `normalize_layout`; nothing saved gives
    /// "Details + Dates".
    pub fn from_json(v: Option<&Value>) -> Layout {
        let mut l = Layout {
            columns: ["name", "status", "size", "type", "created", "modified"].into_iter().filter_map(Column::from_key).collect(),
            widths: Column::ALL.map(Column::default_width),
            sort: Sort::default(),
            mode: None,
        };
        let Some(Value::Object(m)) = v else { return l };
        let mut cols = vec![];
        for c in m.get("columns").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(Column::from_key) {
            if !cols.contains(&c) {
                cols.push(c);
            }
        }
        if !cols.contains(&Column::Name) {
            cols.insert(0, Column::Name);
        }
        l.columns = cols;
        for (k, w) in m.get("widths").and_then(Value::as_object).into_iter().flatten() {
            if let (Some(c), Some(w)) = (Column::from_key(k), w.as_i64()) {
                if w >= 24 {
                    l.widths[c as usize] = w;
                }
            }
        }
        if let Some(c) = m.get("sort_column").and_then(Value::as_str).and_then(Column::from_key) {
            l.sort.col = c;
        }
        l.sort.asc = !m.get("sort_desc").and_then(Value::as_bool).unwrap_or(false);
        l.sort.folders_first = m.get("folders_first").and_then(Value::as_bool).unwrap_or(true);
        l.sort.group = m.get("group_by").and_then(Value::as_str).and_then(Group::from_key).unwrap_or_default();
        l.mode = m.get("mode").and_then(Value::as_str).filter(|s| ["list", "columns", "thumbs", "river"].contains(s)).map(str::to_string);
        l
    }

    pub fn to_json(&self) -> Value {
        let widths: Map<String, Value> = Column::ALL.iter().map(|c| (c.key().to_string(), json!(self.widths[*c as usize]))).collect();
        let mut v = json!({
            "columns": self.columns.iter().map(|c| c.key()).collect::<Vec<_>>(),
            "widths": widths,
            "sort_column": self.sort.col.key(),
            "sort_desc": !self.sort.asc,
            "folders_first": self.sort.folders_first,
        });
        if self.sort.group != Group::None {
            v["group_by"] = json!(self.sort.group.key());
        }
        if let Some(m) = &self.mode {
            v["mode"] = json!(m);
        }
        v
    }
}

/// A folder's key in "folder_layouts": the path as Python's normcase(normpath()) gives it.
pub fn folder_key(path: &str) -> String {
    if path.is_empty() || path.starts_with("::") {
        return path.to_string();
    }
    let mut p = path.replace('/', "\\");
    while p.len() > 3 && p.ends_with('\\') {
        p.pop();
    }
    if p.len() == 2 && p.ends_with(':') {
        p.push('\\');
    }
    p.to_lowercase()
}

/// A folder's layout: its own if it has one (true), else the shared one.
pub fn for_folder(settings: &Settings, path: &str) -> (Layout, bool) {
    if let Some(v) = settings.value("folder_layouts").and_then(|m| m.get(folder_key(path))).filter(|v| v.is_object()) {
        return (Layout::from_json(Some(v)), true);
    }
    (Layout::from_json(settings.value("view")), false)
}

/// The sort in force: Columns view keeps folders first (as Windows orders its columns), and
/// isn't grouped.
pub fn sort_in(mode: Mode, how: Sort) -> Sort {
    if mode == Mode::Columns { Sort { folders_first: true, group: Group::None, ..how } } else { how }
}

pub fn sort_now(s: &State) -> Sort {
    sort_in(s.grid.mode, s.layout.sort)
}

/// Takes up a folder's layout (opened, or its tab shown again).
pub fn adopt(s: &mut State, path: &str) {
    let (l, own) = for_folder(&s.settings, path);
    s.layout = l;
    s.own_layout = own;
}

/// Keeps the layout where it belongs: the folder's own, or the shared one.
fn store(s: &mut State) {
    let v = s.layout.to_json();
    let changed = if s.own_layout {
        let mut m = s.settings.value("folder_layouts").and_then(Value::as_object).cloned().unwrap_or_default();
        m.insert(folder_key(&s.folder), v);
        s.settings.set("folder_layouts", Value::Object(m))
    } else {
        s.settings.set("view", v)
    };
    if changed {
        save_soon(s);
    }
}

/// In a synced folder (OneDrive, iCloud…) the Status column shows; elsewhere it would be
/// empty, so it stays in the layout but out of sight.
pub fn synced(s: &State) -> bool {
    let f = s.folder.to_lowercase();
    let under = |var: &str| {
        std::env::var(var).ok().filter(|r| !r.is_empty()).is_some_and(|r| {
            let r = r.trim_end_matches('\\').to_lowercase();
            f == r || f.starts_with(&format!("{r}\\"))
        })
    };
    under("OneDrive") || under("OneDriveConsumer") || under("OneDriveCommercial") || s.entries.iter().any(|e| e.attrs & CLOUD_BITS != 0)
}

/// The columns after Name that the header shows now (none outside the list).
pub fn shown(s: &State) -> Vec<Column> {
    if s.grid.mode != Mode::List {
        return vec![];
    }
    s.layout.columns.iter().copied().filter(|&c| c != Column::Name && (c != Column::Status || s.in_cloud)).collect()
}

fn width(s: &State, c: Column) -> f32 {
    s.fit.get(&c).copied().unwrap_or(s.layout.widths[c as usize] as f32)
}

/// The header's columns handed to the window (after a folder shows, a view or layout change).
pub fn show_cols(s: &mut State, ui: &MainWindow) {
    let cols = shown(s);
    let infos: Vec<ColInfo> = cols
        .iter()
        .map(|&c| ColInfo { key: c.index(), title: c.title().into(), w: width(s, c), right: c == Column::Size, icons: c == Column::Status })
        .collect();
    ui.set_cols_w(infos.iter().map(|c| c.w).sum());
    // the same columns: changed in place (a column being resized or dragged keeps the mouse)
    if s.cols.row_count() == infos.len() && s.cols.iter().zip(&infos).all(|(a, b)| a.key == b.key) {
        for (i, c) in infos.into_iter().enumerate() {
            if s.cols.row_data(i).as_ref() != Some(&c) {
                s.cols.set_row_data(i, c);
            }
        }
    } else {
        s.cols.set_vec(infos);
    }
}

/// "Fit columns to content": each column as wide as its widest item (not saved: your own
/// widths come back when it's turned off). Measured from the few longest texts only.
pub fn fit(s: &mut State) {
    s.fit.clear();
    if !s.settings.bool("auto_fit_columns", false) {
        return;
    }
    const PAD: f32 = 22.0;
    let es = &s.entries;
    let widest = |mut texts: Vec<String>| -> f32 {
        texts.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
        texts.truncate(16);
        shell::name_widths(texts.iter().map(String::as_str)).into_iter().fold(0.0, f32::max)
    };
    let mut fitted = HashMap::new();
    let kept = kept(s);
    for c in s.layout.columns.iter().copied().filter(|&c| c != Column::Name && !kept.contains(&(c as u64))) {
        let w = match c {
            Column::Size => widest(vec!["999.9 MB".into(), "1023 KB".into(), "1,023 B".into()]),
            Column::Type => {
                let mut kinds: Vec<String> = es.iter().map(|e| e.type_name.clone()).collect();
                kinds.sort_unstable();
                kinds.dedup();
                widest(kinds)
            }
            Column::Modified | Column::Created | Column::Accessed => widest(
                es.iter()
                    .take(24)
                    .map(|e| shell::local_time(match c {
                        Column::Modified => e.mtime,
                        Column::Created => e.ctime,
                        _ => e.atime,
                    }))
                    .collect(),
            ),
            Column::Ext => {
                let mut exts: Vec<String> = es.iter().map(|e| e.ext.clone()).collect();
                exts.sort_unstable();
                exts.dedup();
                widest(exts)
            }
            Column::Attrs => {
                let mut a: Vec<u32> = es.iter().map(|e| e.attrs).collect();
                a.sort_unstable();
                a.dedup();
                widest(a.into_iter().map(folder::attr_string).collect())
            }
            _ => c.default_width() as f32 - PAD,
        };
        let title = shell::name_widths([c.title()].into_iter()).first().copied().unwrap_or(0.0) + 40.0;
        fitted.insert(c, (w + PAD).max(title).max(48.0).ceil());
    }
    s.fit = fitted;
}

/// The list again after the layout changed what's in its rows or their order.
fn reshow(s: &mut State, ui: &MainWindow, resort: bool) {
    let keep = keep_now(s, ui);
    if resort {
        let how = sort_now(s);
        folder::sort(&mut s.entries, how);
    }
    let current = ui.get_current();
    show(s, ui, &keep, current);
    ui.invoke_show_row(ui.get_current());
    probe(s, ui);
}

/// A click on a column's header: by it, or the other way if it already is.
pub fn sort_by(i: i32) {
    with(|s, ui| {
        let col = Column::from_index(i);
        if s.layout.sort.col == col {
            s.layout.sort.asc = !s.layout.sort.asc;
        } else {
            s.layout.sort.col = col;
            s.layout.sort.asc = true;
        }
        store(s);
        reshow(s, ui, true);
    })
}

/// The Sort menu: a column (its direction kept), or a direction.
pub fn sort(col: Option<Column>, asc: Option<bool>) {
    with(|s, ui| {
        if let Some(c) = col {
            s.layout.sort.col = c;
        }
        if let Some(a) = asc {
            s.layout.sort.asc = a;
        }
        store(s);
        reshow(s, ui, true);
    })
}

/// Folders on top, or sorted among the files by the column alone.
pub fn toggle_folders_first() {
    with(|s, ui| {
        s.layout.sort.folders_first = !s.layout.sort.folders_first;
        store(s);
        reshow(s, ui, true);
    })
}

/// Sort ▸ Group by.
pub fn group_by(g: Group) {
    with(|s, ui| {
        if s.layout.sort.group == g {
            return;
        }
        s.layout.sort.group = g;
        store(s);
        reshow(s, ui, true);
    })
}

/// A column shown or hidden from the header's menu (Name always stays).
pub fn toggle_column(c: Column) {
    if c == Column::Name {
        return;
    }
    with(|s, ui| {
        if let Some(i) = s.layout.columns.iter().position(|&x| x == c) {
            s.layout.columns.remove(i);
        } else {
            s.layout.columns.push(c);
        }
        store(s);
        reshow(s, ui, false); // the rows get the new column's texts
    })
}

/// Columns you sized by hand while "Fit columns to content" is on: they keep your width
/// (saved) until Fit is turned on again.
fn kept(s: &State) -> Vec<u64> {
    s.settings.value("fit_kept").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default()
}

pub fn toggle_fit() {
    with(|s, ui| {
        let on = !s.settings.bool("auto_fit_columns", false);
        if s.settings.set("auto_fit_columns", on) {
            save_soon(s);
        }
        if on && s.settings.set("fit_kept", serde_json::Value::Array(vec![])) {
            save_soon(s);
        }
        fit(s);
        show_cols(s, ui);
        probe(s, ui);
    })
}

/// Dragging a column's left edge (`ci` among the columns after Name; they sit against the
/// right end, so that's the edge that moves): live.
pub fn resize(ci: i32, w: f32) {
    with(|s, ui| {
        let Some(&c) = shown(s).get(ci as usize) else { return };
        let w = w.clamp(24.0, 2000.0).round();
        s.layout.widths[c as usize] = w as i64;
        if s.settings.bool("auto_fit_columns", false) {
            // sized by hand: Fit leaves this column alone from now on
            s.fit.remove(&c);
            let mut k = kept(s);
            if !k.contains(&(c as u64)) {
                k.push(c as u64);
                s.settings.set("fit_kept", serde_json::Value::Array(k.into_iter().map(Into::into).collect()));
            }
        }
        show_cols(s, ui);
    })
}

/// The edge let go: the width is kept.
pub fn resize_done() {
    with(|s, ui| {
        store(s);
        save_soon(s); // fit_kept too
        probe(s, ui);
    })
}

/// Where a column dragged to header position `x` would go: before the `t`-th column after
/// Name, drawn at `left` (header width `hw`).
fn slot(s: &State, x: f32, hw: f32) -> (usize, f32) {
    let ws: Vec<f32> = shown(s).into_iter().map(|c| width(s, c)).collect();
    let mut left = 4.0 + (hw - 8.0 - ws.iter().sum::<f32>()).max(0.0);
    let mut t = 0;
    let mut at = left;
    for (i, w) in ws.iter().enumerate() {
        if x > left + w / 2.0 {
            t = i + 1;
            at = left + w;
        }
        left += w;
    }
    (t, at)
}

/// A column's header being dragged: a line where it would go.
pub fn drag(ci: i32, x: f32, hw: f32) {
    with(|s, ui| {
        let (t, at) = slot(s, x, hw);
        let ci = ci as usize;
        ui.set_col_drop_x(if t == ci || t == ci + 1 { -1.0 } else { at });
    })
}

/// ...and dropped there.
pub fn dropped(ci: i32, x: f32, hw: f32) {
    with(|s, ui| {
        ui.set_col_drop_x(-1.0);
        let (t, _) = slot(s, x, hw);
        let ci = ci as usize;
        let mut order = shown(s);
        if ci >= order.len() || t == ci || t == ci + 1 {
            return;
        }
        let c = order.remove(ci);
        order.insert(if t > ci { t - 1 } else { t }, c);
        // a Status column out of sight here (not a synced folder) keeps its place
        let old = &s.layout.columns;
        let mut cols = vec![Column::Name];
        cols.extend(order);
        if let Some(i) = old.iter().position(|&x| x == Column::Status).filter(|_| !cols.contains(&Column::Status)) {
            cols.insert(i.min(cols.len()), Column::Status);
        }
        s.layout.columns = cols;
        store(s);
        reshow(s, ui, false);
    })
}

/// The header menu's "Save layout for all folders", "...for this folder", "Use the shared
/// layout here".
pub fn keep_for(all: bool) {
    with(|s, ui| {
        let name = folder::display_name(&s.folder);
        if all {
            if s.settings.set("view", s.layout.to_json()) {
                save_soon(s);
            }
            message(s, ui, "Column layout saved for all folders".into());
        } else {
            s.own_layout = true;
            store(s);
            message(s, ui, format!("Column layout saved for {name}"));
        }
        probe(s, ui);
    })
}

pub fn use_shared() {
    with(|s, ui| {
        let key = folder_key(&s.folder);
        let mut m = s.settings.value("folder_layouts").and_then(Value::as_object).cloned().unwrap_or_default();
        if m.remove(&key).is_some() && s.settings.set("folder_layouts", Value::Object(m)) {
            save_soon(s);
        }
        let folder = s.folder.clone();
        adopt(s, &folder);
        message(s, ui, format!("{} uses the shared layout again", folder::display_name(&folder)));
        reshow(s, ui, true);
    })
}

/// For tests: the header's columns ("key:width"), the sort, folders first, the grouping and
/// its headings ("title:count"), the folder's own
/// layout or the shared one.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let cols: Vec<String> = s.cols.iter().map(|c| format!("{}:{}", Column::from_index(c.key).key(), c.w)).collect();
    format!(
        "header={}\nsort={}{}\nfolders_first={}\ngroup={}\nheads={}\nown_layout={}\ncol_drop={}\n",
        cols.join("|"),
        s.layout.sort.col.key(),
        if s.layout.sort.asc { "" } else { " desc" },
        s.layout.sort.folders_first as u8,
        s.layout.sort.group.key(),
        s.rows.heads().iter().map(|h| format!("{}:{}", h.title, h.count)).collect::<Vec<_>>().join("|"),
        s.own_layout as u8,
        ui.get_col_drop_x() >= 0.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_read_as_the_python_app_writes_them() {
        let d = Layout::from_json(None);
        assert_eq!(d.columns.iter().map(|c| c.key()).collect::<Vec<_>>(), ["name", "status", "size", "type", "created", "modified"]);
        assert_eq!(d.sort, Sort::default());
        let v = json!({"columns": ["size", "bogus", "modified", "size"], "widths": {"size": 120, "type": 10, "nope": 50},
                       "sort_column": "modified", "sort_desc": true, "folders_first": false, "group_by": "type", "mode": "river"});
        let l = Layout::from_json(Some(&v));
        assert_eq!(l.columns, [Column::Name, Column::Size, Column::Modified]); // Name added, unknowns and repeats dropped
        assert_eq!(l.widths[Column::Size as usize], 120);
        assert_eq!(l.widths[Column::Type as usize], 150); // under 24: the default
        assert_eq!(l.sort, Sort { col: Column::Modified, asc: false, folders_first: false, group: Group::Type });
        assert_eq!(l.mode.as_deref(), Some("river"));
        assert_eq!(Layout::from_json(Some(&l.to_json())), l);
    }

    #[test]
    fn folder_keys_match_pythons() {
        assert_eq!(folder_key("C:\\Users\\Me\\"), "c:\\users\\me");
        assert_eq!(folder_key("D:"), "d:\\");
        assert_eq!(folder_key("D:\\"), "d:\\");
        assert_eq!(folder_key("c:/x/Y"), "c:\\x\\y");
    }
}
