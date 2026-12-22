//! Columns view (part 8.9b), like macOS Finder's and the Python app's: the drives, then each
//! folder on the way to this one, each a column with the way here lit; then this folder's own
//! column, which is the list itself (narrowed: selection, renaming, the menus and search work
//! as in the list); then, after a short rest on an item, a peek into the folder selected or a
//! preview of the file selected.
//!
//! Moving is ordinary moving: → opens the folder selected, ← goes up with the folder you came
//! out of selected, and a click in another column opens that column's folder with what was
//! clicked selected. The other columns are read on threads (and kept), never on the window's.

use std::sync::Arc;

use burrow_core::listing;

use super::*;
use crate::grid::Mode;
use crate::shell::IconSize;
use crate::thumbs;

/// A rest this long on an item shows what's in it (arrowing quickly down a list reads nothing).
const PEEK_AFTER: Duration = Duration::from_millis(60);

#[derive(Clone)]
struct Item {
    name: String,
    is_dir: bool,
    ext: String,
    size: u64,
    /// the drives column: where it goes ("C:\")
    path: String,
}

pub struct Columns {
    /// the folders shown to the left ("" for the drives), and what's in them
    chain: Vec<String>,
    listings: HashMap<String, Arc<Vec<Item>>>,
    model: Rc<VecModel<ColumnData>>,
    peek: Rc<VecModel<ColRow>>,
    /// what the peek or preview shows now (a path), and the newest peek asked for
    peeked: String,
    token: u64,
    timer: Timer,
}

impl Default for Columns {
    fn default() -> Self {
        Columns {
            chain: vec![],
            listings: HashMap::new(),
            model: Rc::new(VecModel::default()),
            peek: Rc::new(VecModel::default()),
            peeked: String::new(),
            token: 0,
            timer: Timer::default(),
        }
    }
}

/// The window's models (once, at start).
pub fn attach(s: &State, ui: &MainWindow) {
    ui.set_columns(ModelRc::from(s.columns.model.clone()));
    ui.set_peek_rows(ModelRc::from(s.columns.peek.clone()));
}

/// The folders leading to `folder`, the drives first ("").
pub fn chain_of(folder: &str) -> Vec<String> {
    let mut up = vec![];
    // inside an archive: its folders up to its top, then the archive's own folder and on up
    let parent = |p: &str| {
        if crate::arcview::of_place(p).is_some() {
            crate::arcview::up_of(p)
        } else if crate::rclone::of_place(p).is_some() {
            crate::rclone::up_of(p).filter(|u| u != crate::home::HOME) // a remote's columns start at its top
        } else {
            folder::parent(p)
        }
    };
    let mut p = parent(folder);
    while let Some(x) = p {
        p = parent(&x);
        up.push(x);
    }
    up.push(String::new());
    up.reverse();
    up
}

fn key(path: &str) -> String {
    path.to_lowercase()
}

/// Reads a folder for a column (on a thread): sorted as the list is, folders first.
fn list(path: &str, hidden: bool, how: folder::Sort) -> Vec<Item> {
    if path.is_empty() {
        return shell::drives(false).into_iter().map(|d| Item { name: d.label, is_dir: true, ext: String::new(), size: 0, path: d.path }).collect();
    }
    let items = match crate::arcview::of_place(path) {
        Some((archive, inner)) => crate::arcview::items(archive, inner).unwrap_or_default(),
        None if crate::rclone::of_place(path).is_some() => {
            let (r, i) = crate::rclone::of_place(path).unwrap_or_default();
            crate::rclone::items(&r, &i).unwrap_or_default()
        }
        None => match listing::list_dir(path, hidden) {
            Ok(items) => items,
            Err(_) => return vec![],
        },
    };
    let mut entries: Vec<Entry> = items.into_iter().map(|i| Entry::new(i, |ext, dir| shell::KINDS.type_name(ext, dir))).collect();
    folder::sort(&mut entries, folder::Sort { folders_first: true, group: Default::default(), ..how });
    entries.into_iter().map(|e| Item { size: e.size, path: String::new(), name: e.name, is_dir: e.is_dir, ext: e.ext }).collect()
}

fn rows(s: &mut State, items: &[Item]) -> Vec<ColRow> {
    let size = IconSize::for_px(s.grid.icon_px);
    items
        .iter()
        .map(|it| ColRow {
            name: it.name.as_str().into(),
            icon: image(s, &it.ext, it.is_dir, size),
            is_dir: it.is_dir,
            size: if it.is_dir { SharedString::new() } else { folder::human_size(it.size).into() },
        })
        .collect()
}

/// After the list showed (a folder opened, a refresh, the view chosen): the columns to the
/// left follow, and the peek or preview.
pub fn update(s: &mut State, ui: &MainWindow) {
    if s.grid.mode != Mode::Columns || s.folder.is_empty() {
        if s.columns.model.row_count() > 0 {
            s.columns.model.set_vec(vec![]);
        }
        ui.set_peek_shown(false);
        ui.set_preview_shown(false);
        s.columns.peeked.clear();
        if ui.get_pane_shown() {
            current_changed(s, ui);
        }
        return;
    }
    let chain = chain_of(&s.folder);
    // another folder: its columns shown from what's known, all read again (they may have
    // changed); the same one (typing, sorting): only what's missing
    let same = chain.len() == s.columns.chain.len() && chain.iter().zip(&s.columns.chain).all(|(a, b)| a.eq_ignore_ascii_case(b));
    let todo: Vec<String> = chain.iter().filter(|p| !same || !s.columns.listings.contains_key(&key(p))).cloned().collect();
    s.columns.chain = chain;
    if !same || s.columns.model.row_count() == 0 {
        show_chain(s);
    }
    if !todo.is_empty() {
        let (hidden, how) = (s.show_hidden, s.layout.sort);
        std::thread::spawn(move || {
            shell::init_com();
            let read: Vec<(String, Vec<Item>)> = todo.into_iter().map(|p| (key(&p), list(&p, hidden, how))).collect();
            let _ = slint::invoke_from_event_loop(move || {
                with(|s, ui| {
                    for (k, v) in read {
                        s.columns.listings.insert(k, Arc::new(v));
                    }
                    show_chain(s);
                    probe(s, ui);
                })
            });
        });
    }
    ui.set_wide_column(s.find.searched);
    current_changed(s, ui);
}

/// The columns to the left, from what's been read.
fn show_chain(s: &mut State) {
    let mut out = vec![];
    let chain = s.columns.chain.clone();
    for (k, p) in chain.iter().enumerate() {
        let next = chain.get(k + 1).cloned().unwrap_or_else(|| s.folder.clone());
        let items = s.columns.listings.get(&key(p)).cloned().unwrap_or_default();
        let selected = if p.is_empty() {
            items.iter().position(|it| next.to_lowercase().starts_with(&it.path.to_lowercase()) && !it.path.is_empty())
        } else {
            let name = crate::arcview::leaf(&next).or_else(|| crate::rclone::leaf(&next)).unwrap_or_else(|| folder::display_name(&next));
            items.iter().position(|it| it.name.eq_ignore_ascii_case(&name))
        };
        out.push(ColumnData { rows: ModelRc::new(VecModel::from(rows(s, &items))), selected: selected.map(|i| i as i32).unwrap_or(-1) });
    }
    let model = &s.columns.model;
    let old = model.row_count();
    for (k, c) in out.into_iter().enumerate() {
        if k < old {
            model.set_row_data(k, c);
        } else {
            model.push(c);
        }
    }
    for k in (chain.len()..old).rev() {
        model.remove(k);
    }
}

/// The current row moved: after a moment's rest, the peek or preview shows it.
pub fn current_changed(s: &mut State, ui: &MainWindow) {
    let pane = pane(s, ui);
    if s.grid.mode != Mode::Columns && !pane {
        return;
    }
    let target = usize::try_from(ui.get_current()).ok().and_then(|r| s.view.get(r)).map(|&i| s.entries[i].path(&s.folder));
    let Some(target) = target.filter(|_| pane || !s.find.searched) else {
        crate::look::stop_pane(s, ui);
        s.columns.peeked.clear();
        ui.set_peek_shown(false);
        ui.set_preview_shown(false);
        return;
    };
    if target.eq_ignore_ascii_case(&s.columns.peeked) {
        return;
    }
    s.columns.timer.start(TimerMode::SingleShot, PEEK_AFTER, || with(peek_now));
}

/// The preview pane is open (and not in Columns view, which has its own).
fn pane(s: &State, ui: &MainWindow) -> bool {
    s.grid.mode != Mode::Columns && ui.get_pane_shown()
}

/// The preview pane's layouts, as the setting names them: a strip under the list, a card at
/// the top right, a column on the right.
const LAYOUTS: [&str; 3] = ["strip", "card", "side"];

pub fn layout_index(s: &State) -> i32 {
    let v = s.settings.string("preview_layout");
    LAYOUTS.iter().position(|l| *l == v).unwrap_or(1) as i32
}

/// One of the preview's layout buttons: it moves there (a playing video stops: its place changed).
pub fn pick_layout(k: i32) {
    crate::with(|s, ui| {
        let k = k.clamp(0, 2);
        if ui.get_preview_layout() == k {
            return;
        }
        crate::look::stop_pane(s, ui);
        ui.set_preview_layout(k);
        if s.settings.set("preview_layout", LAYOUTS[k as usize]) {
            crate::save_soon(s);
        }
        crate::probe(s, ui);
    });
}

/// Alt+P: the preview pane opens or closes.
pub fn toggle_pane(s: &mut State, ui: &MainWindow) {
    let on = !ui.get_pane_shown();
    crate::look::stop_pane(s, ui);
    ui.set_pane_shown(on);
    if s.settings.set("preview_pane", on) {
        crate::save_soon(s);
    }
    if s.grid.mode != Mode::Columns {
        ui.set_preview_shown(false);
        s.columns.peeked.clear();
        if on {
            peek_now(s, ui);
        }
    }
    probe(s, ui);
}

fn peek_now(s: &mut State, ui: &MainWindow) {
    crate::look::stop_pane(s, ui);
    let Some(&i) = usize::try_from(ui.get_current()).ok().and_then(|r| s.view.get(r)) else {
        ui.set_preview_playable(false);
        return;
    };
    let e = s.entries[i].clone();
    ui.set_preview_playable(crate::look::playable(&e.ext, e.is_dir));
    let path = e.path(&s.folder);
    s.columns.peeked = path.clone();
    s.columns.token += 1;
    let token = s.columns.token;
    if pane(s, ui) {
        // the pane: a folder shows like a file (no peek into it)
        ui.set_preview_name(e.name.as_str().into());
        ui.set_preview_kind(e.type_name.as_str().into());
        ui.set_preview_size(if e.is_dir && !e.sized { SharedString::new() } else { folder::human_size(e.size).into() });
        ui.set_preview_date(if e.mtime > 0.0 { shell::local_time(e.mtime).into() } else { SharedString::new() });
        show_picture(s, ui, &e, &path);
        ui.set_preview_shown(true);
    } else if e.is_dir {
        ui.set_preview_shown(false);
        // known already: at once; read again either way
        if let Some(items) = s.columns.listings.get(&key(&path)).cloned() {
            let r = rows(s, &items);
            s.columns.peek.set_vec(r);
            ui.set_peek_shown(true);
        } else {
            s.columns.peek.set_vec(vec![]);
            ui.set_peek_shown(true);
        }
        let (hidden, how) = (s.show_hidden, s.layout.sort);
        std::thread::spawn(move || {
            shell::init_com();
            let items = list(&path, hidden, how);
            let _ = slint::invoke_from_event_loop(move || {
                with(|s, ui| {
                    s.columns.listings.insert(key(&path), Arc::new(items.clone()));
                    if s.columns.token == token {
                        let r = rows(s, &items);
                        s.columns.peek.set_vec(r);
                        ui.set_peek_shown(true);
                        probe(s, ui);
                    }
                })
            });
        });
    } else {
        ui.set_peek_shown(false);
        ui.set_preview_name(e.name.as_str().into());
        ui.set_preview_kind(e.type_name.as_str().into());
        ui.set_preview_size(folder::human_size(e.size).into());
        ui.set_preview_date(shell::local_time(e.mtime).into());
        show_picture(s, ui, &e, &path);
        ui.set_preview_shown(true);
    }
    probe(s, ui);
}

/// The file's picture (Windows' thumbnail, made like Thumbnails'), else its big icon.
fn show_picture(s: &mut State, ui: &MainWindow, e: &Entry, path: &str) {
    ui.set_preview_text(SharedString::new());
    ui.set_preview_colored(false);
    if !e.is_dir {
        // a text file shows its first lines, an archive what's inside (read on a thread)
        let (path, token, wants) = (path.to_string(), s.columns.token, crate::peek::wants(s));
        std::thread::spawn(move || {
            let Some(peek) = crate::peek::read(&path, wants) else { return };
            let _ = slint::invoke_from_event_loop(move || {
                with(|s, ui| {
                    if s.columns.token == token && !ui.get_preview_has_picture() {
                        if let Some((l, d)) = crate::peek::styled(&peek) {
                            ui.set_preview_code_l(l);
                            ui.set_preview_code_d(d);
                            ui.set_preview_colored(true);
                        }
                        ui.set_preview_text(peek.text.into());
                        probe(s, ui);
                    }
                })
            });
        });
    }
    match if e.is_dir { None } else { thumbs::get(&thumbs::key(path.to_string(), e.mtime)) } {
        Some(img) => {
            ui.set_preview_picture(img);
            ui.set_preview_has_picture(true);
        }
        None => {
            let icon = match if e.is_dir { crate::foldercolor::color_of(path, e.attrs) } else { None } {
                Some(c) => crate::foldercolor::image(c, IconSize::Jumbo),
                None => image(s, &e.ext, e.is_dir, IconSize::Jumbo),
            };
            ui.set_preview_picture(icon);
            ui.set_preview_has_picture(false);
        }
    }
}

/// Pictures arrived: the preview's may be among them.
pub fn arrived(s: &mut State, ui: &MainWindow) {
    if (s.grid.mode != Mode::Columns && !pane(s, ui)) || !ui.get_preview_shown() || ui.get_preview_has_picture() {
        return;
    }
    let Some(&i) = usize::try_from(ui.get_current()).ok().and_then(|r| s.view.get(r)) else { return };
    let e = s.entries[i].clone();
    let path = e.path(&s.folder);
    if path.eq_ignore_ascii_case(&s.columns.peeked) {
        show_picture(s, ui, &e, &path);
        probe(s, ui);
    }
}

/// A click in another column (`col`: one to the left; -1: the peek): that column's folder
/// opens with what was clicked selected; a double-click on a folder goes into it.
/// A row of a column (or the peek) dragged: Windows carries that file or folder wherever
/// it's let go, as a name dragged from the list.
pub fn drag(col: i32, row: i32, x: f32, y: f32) {
    let path = with(|s, _| {
        let folder = if col < 0 { s.columns.peeked.clone() } else { s.columns.chain.get(col as usize)?.clone() };
        let items = s.columns.listings.get(&key(&folder)).cloned()?;
        let it = items.get(row.max(0) as usize)?;
        (!folder.is_empty()).then(|| burrow_core::walk::join(&folder, &it.name)) // not a drive
    });
    if let Some(p) = path {
        crate::menu::drag_paths(vec![p], x, y);
    }
}

pub fn clicked(col: i32, row: i32, double: bool) {
    let go = with(|s, _| {
        let (folder, items) = if col < 0 {
            let f = s.columns.peeked.clone();
            let items = s.columns.listings.get(&key(&f)).cloned()?;
            (f, items)
        } else {
            let f = s.columns.chain.get(col as usize)?.clone();
            let items = s.columns.listings.get(&key(&f)).cloned()?;
            (f, items)
        };
        let it = items.get(row.max(0) as usize)?.clone();
        Some(if folder.is_empty() {
            (it.path.clone(), Keep::default()) // a drive: open it
        } else if double && it.is_dir {
            (burrow_core::walk::join(&folder, &it.name), Keep::default())
        } else {
            (folder, Keep::one(&it.name))
        })
    });
    if let Some((path, keep)) = go {
        request(path, keep, true, Undo::None, false);
    }
}

/// For the probe: each column to the left as "folder>lit name", the peek's names, the preview.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let cols: Vec<String> = s
        .columns
        .model
        .iter()
        .zip(&s.columns.chain)
        .map(|(c, p)| {
            let lit = usize::try_from(c.selected).ok().and_then(|i| c.rows.row_data(i)).map(|r| r.name.to_string()).unwrap_or_default();
            format!("{}>{lit}", if p.is_empty() { "drives" } else { p })
        })
        .collect();
    let peek: Vec<String> = if ui.get_peek_shown() { s.columns.peek.iter().map(|r| r.name.to_string()).collect() } else { vec![] };
    format!(
        "columns={}\npeek={}\npreview={}\npreview_picture={}\npreview_px={}\n",
        cols.join("|"),
        peek.join("|"),
        if ui.get_preview_shown() { ui.get_preview_name().to_string() } else { String::new() },
        ui.get_preview_has_picture() as u8,
        ui.get_preview_picture().size().width
    )
}

#[cfg(test)]
mod tests {
    use super::chain_of;

    #[test]
    fn the_folders_leading_here() {
        assert_eq!(chain_of(r"C:\Users\z"), vec!["".to_string(), r"C:\".into(), r"C:\Users".into()]);
        assert_eq!(chain_of(r"C:\"), vec!["".to_string()]);
    }
}
