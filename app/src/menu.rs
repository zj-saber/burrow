//! The mouse's ways to act on files (part 8.6): Burrow's own right-click menu (kept short on
//! purpose, as in the Python app), archives, and drag and drop with Explorer and between tabs.
//! The same menu shows the command bar's and ☰'s menus (part 8.7), with one submenu level.

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;

use super::*;
use crate::archive::{self, Start};
use crate::files::{Engine, later};
use crate::{clipboard, dnd, fileops};

// ----- the menu

pub(crate) fn item(id: &str, text: &str, keys: &str) -> MenuItem {
    MenuItem { id: id.into(), text: text.into(), keys: keys.into(), enabled: true, checked: false, separator: false, submenu: false, swatch: Default::default() }
}

pub(crate) fn sep() -> MenuItem {
    MenuItem { separator: true, ..item("", "", "") }
}

/// An entry that opens another menu (its id is that menu's kind).
pub(crate) fn sub(id: &str, text: &str) -> MenuItem {
    MenuItem { submenu: true, ..item(id, text, "") }
}

fn first_enabled(items: &[MenuItem]) -> i32 {
    items.iter().position(|m| m.enabled && !m.separator).map_or(-1, |i| i as i32)
}

/// Shows a menu at window point (x, y).
pub(crate) fn show_menu(s: &State, ui: &MainWindow, items: Vec<MenuItem>, x: f32, y: f32, keyboard: bool) {
    let first = first_enabled(&items);
    ui.set_menu_items(ModelRc::new(VecModel::from(items)));
    ui.set_menu_x(x);
    ui.set_menu_y(y);
    ui.set_menu_focus(if keyboard { first } else { -1 });
    ui.set_sub_shown(false);
    ui.set_menu_shown(true);
    probe(s, ui);
}

/// The selected items: path, and whether it's a folder.
pub(crate) fn selected(s: &State) -> Vec<(String, bool)> {
    s.sel.indices().filter_map(|r| s.view.get(r)).map(|&i| (s.entries[i].path(&s.folder), s.entries[i].is_dir)).collect()
}

fn file_items(s: &State, sel: &[(String, bool)]) -> Vec<MenuItem> {
    let mut v = vec![item("open", "Open", "Enter")];
    if sel.iter().any(|(_, d)| *d) {
        v.push(item("open_tab", "Open in new tab", "Ctrl+Enter"));
        v.push(item("open_window", "Open in new window", ""));
    }
    if let [(_, false)] = sel {
        v.push(item("open_with", "Open with…", ""));
    }
    v.extend([sep(), item("cut", "Cut", "Ctrl+X"), item("copy", "Copy", "Ctrl+C"), item("copy_path", "Copy path", "Ctrl+Shift+C")]);
    v.extend([sep(), item("rename", "Rename", "F2"), item("delete", "Delete", "Del")]);
    if s.settings.bool("context_archive", true) && archive::tool().is_some() {
        v.push(sep());
        if sel.iter().all(|(p, d)| !d && archive::is_archive(fileops::file_name(p))) {
            v.push(item("extract_here", "Extract here", ""));
            let label = match sel {
                [(one, _)] => format!("Extract to \"{}\\\"", archive::folder_name(one)),
                _ => "Extract each to its own folder".into(),
            };
            v.push(item("extract_folder", &label, ""));
        }
        v.push(item("compress", "Add to archive…", ""));
    }
    // color tags (any file or folder); folders on this PC can be colored (Explorer shows it too)
    let tags = s.settings.bool("show_tags", true);
    let color = !crate::LITE && sel.iter().any(|(p, d)| *d && !p.starts_with(r"\\") && p.len() > 3);
    if tags || color {
        v.push(sep());
    }
    if tags {
        v.push(sub("tags", "Tags"));
    }
    if color {
        v.push(sub("folder_color", "Folder color"));
    }
    v.push(sep());
    let on_shelf = !sel.is_empty() && sel.iter().all(|(p, _)| crate::shelf::contains(p));
    v.push(item("shelf_add", if on_shelf { "Remove from shelf" } else { "Add to shelf" }, ""));
    if sel.iter().any(|(_, d)| !d) {
        v.push(item("checksums", "Checksums…", ""));
    }
    v.extend([item("explorer", "Show in Explorer", ""), item("properties", "Properties", "Alt+Enter")]);
    v
}

/// Tags' entries: the seven tags (ticked when every selected item has it), then Remove all.
pub(crate) fn tag_items(s: &State) -> Vec<MenuItem> {
    let paths: Vec<String> = selected(s).into_iter().map(|(p, _)| p).collect();
    let store = crate::tags::store();
    let mut v: Vec<MenuItem> = crate::tags::TAGS
        .iter()
        .map(|(id, name, _)| MenuItem {
            checked: !paths.is_empty() && paths.iter().all(|p| store.get(p).iter().any(|t| t == id)),
            swatch: crate::tags::color(id),
            ..item(&format!("tag_{id}"), name, "")
        })
        .collect();
    let any = paths.iter().any(|p| !store.get(p).is_empty());
    v.extend([sep(), MenuItem { enabled: any, ..item("tag_clear", "Remove all tags", "") }]);
    v
}

/// A tag picked: every selected item gets it (or, when all had it, loses it).
fn toggle_tag(id: &str) {
    let (paths, on) = with(|s, _| {
        let paths: Vec<String> = selected(s).into_iter().map(|(p, _)| p).collect();
        let store = crate::tags::store();
        let all = paths.iter().all(|p| store.get(p).iter().any(|t| t == id));
        (paths, !all)
    });
    if paths.is_empty() {
        return;
    }
    crate::tags::set(&paths, id, on);
    let name = crate::tags::name(id).unwrap_or(id);
    with(|s, ui| crate::message(s, ui, if on { format!("Tagged {} {name}", files::items(paths.len())) } else { format!("{name} tag taken off {}", files::items(paths.len())) }));
}

/// The folders "Folder color" colors: the selected ones on this PC (not drives).
pub(crate) fn color_targets(s: &State) -> Vec<String> {
    selected(s).into_iter().filter(|(p, d)| *d && !p.starts_with(r"\\") && p.len() > 3).map(|(p, _)| p).collect()
}

/// Folder color's entries: the ten colors (the one set ticked), then Default.
pub(crate) fn color_items(s: &State) -> Vec<MenuItem> {
    let folders = color_targets(s);
    let current = match folders.as_slice() {
        [one] => crate::foldercolor::color_now(one),
        _ => None,
    };
    let mut v: Vec<MenuItem> = crate::folderpaint::COLORS
        .iter()
        .enumerate()
        .map(|(i, (name, rgb))| MenuItem { checked: current == Some(i), swatch: slint::Color::from_argb_encoded(0xff00_0000 | rgb), ..item(&format!("color_{i}"), name, "") })
        .collect();
    v.extend([sep(), item("color_default", "Default", "")]);
    v
}

/// A color chosen (or Default): the selected folders get it, and the list shows it.
fn set_folder_color(color: Option<usize>) {
    let folders = with(|s, _| color_targets(s));
    if folders.is_empty() {
        return;
    }
    let errors: Vec<String> = folders.iter().filter_map(|f| crate::foldercolor::set_color(f, color).err()).collect();
    let text = if errors.is_empty() {
        let what = color.map_or("the default", |i| crate::folderpaint::COLORS[i].0);
        format!("Set {} folder(s) to {what}. Explorer shows it too.", folders.len())
    } else {
        format!("Couldn't change the color of: {}", errors.join(", "))
    };
    refresh();
    with(|s, ui| {
        crate::sidebar::paint(s, ui);
        crate::message(s, ui, text)
    });
}

fn background_items(s: &State) -> Vec<MenuItem> {
    let can_paste = clipboard::has_files();
    let mut v = vec![];
    for (id, text, keys) in [("paste", "Paste", "Ctrl+V"), ("paste_tc", "Paste with TeraCopy", "Ctrl+Shift+V"), ("paste_builtin", "Paste with built-in copier", "")] {
        v.push(MenuItem { enabled: can_paste, ..item(id, text, keys) });
    }
    let shelf = crate::shelf::items().len();
    if shelf > 0 && !crate::home::is_virtual(&s.folder) {
        v.extend([item("shelf_copy_here", &format!("Copy shelf here ({shelf})"), ""), item("shelf_move_here", &format!("Move shelf here ({shelf})"), "")]);
    }
    v.extend([sep(), item("new_folder", "New folder", "Ctrl+Shift+N"), item("new_file", "New text file", ""), sep()]);
    v.push(item("refresh", "Refresh", "F5"));
    v.push(MenuItem { checked: s.show_hidden, ..item("hidden", "Show hidden files", "Ctrl+H") });
    v.extend([sep(), item("terminal", "Open terminal here", ""), item("explorer", "Show in Explorer", ""), item("properties", "Properties", "")]);
    v
}

/// Right-click at (x, y) in the window, on a row (or -1: empty space); or the menu key
/// (`keyboard`: the selection stays as it is, and the first entry has the focus).
pub fn context_menu(row: i32, x: f32, y: f32, keyboard: bool) {
    let shown = with(|s, ui| {
        if ui.get_dialog_shown() || s.folder.is_empty() || s.folder == crate::home::HOME {
            return false;
        }
        if !keyboard {
            // as in Explorer: a row outside the selection becomes the selection; empty
            // space clears it
            match usize::try_from(row) {
                Ok(r) if r < s.view.len() => {
                    if !s.sel.is_selected(r) {
                        s.sel.only(r);
                    }
                    ui.set_current(row);
                }
                _ => s.sel.clear(),
            }
            sync_selection(s, ui);
        }
        let sel = selected(s);
        if sel.is_empty() && crate::home::is_virtual(&s.folder) {
            return false; // a tag's list: nothing to paste or make there
        }
        let items = if crate::arcview::of_place(&s.folder).is_some() || crate::rclone::of_place(&s.folder).is_some() {
            // inside an archive: read only
            if sel.is_empty() {
                return false;
            }
            vec![item("open", "Open", "Enter")]
        } else if sel.is_empty() {
            background_items(s)
        } else {
            file_items(s, &sel)
        };
        show_menu(s, ui, items, x, y, keyboard);
        true
    });
    if shown {
        later(|| with(|_, ui| ui.invoke_show_menu()));
    }
}

/// A tab right-clicked (in the live pane, or with `other` in the other pane, which comes
/// alive with it): it shows, and its menu opens at window point (x, y).
pub fn tab_menu(other: bool, i: i32, x: f32, y: f32) {
    let i = i.max(0) as usize;
    if other {
        crate::panes::activate(Some(i), None);
    } else {
        crate::switch_tab(i);
    }
    let shown = with(|s, ui| {
        if ui.get_dialog_shown() {
            return false;
        }
        let split = s.other.is_some();
        let mut items = vec![
            item("close_tab", "Close tab", "Ctrl+W"),
            item("new_tab", "New tab", "Ctrl+T"),
            sep(),
            item("tab_split_h", "Open in split right", ""),
            item("tab_split_v", "Open in split below", ""),
        ];
        if split {
            items.extend([item("move_tab", "Move tab to next pane", "Ctrl+Alt+M"), item("rotate_split", "Rotate split (side by side / stacked)", ""), item("unsplit", "Single pane", "")]);
        }
        items.extend([sep(), item("tab_window", "Open in new window", "")]);
        show_menu(s, ui, items, x, y, false);
        true
    });
    if shown {
        later(|| with(|_, ui| ui.invoke_show_menu()));
    }
}

/// A sidebar entry right-clicked (as in the Python app): open it, bookmark it, eject a drive.
pub fn side_menu(path: SharedString, kind: SharedString, x: f32, y: f32) {
    let shown = with(|s, ui| {
        if ui.get_dialog_shown() || path.is_empty() {
            return false;
        }
        let (path, kind) = (path.to_string(), kind.to_string());
        if kind == "shelf" {
            let n = crate::shelf::items().len();
            let here = !s.folder.is_empty() && !crate::home::is_virtual(&s.folder);
            let items = vec![
                item("side_shelf_open", "Open", ""),
                item("side_shelf_show", "Show in folder", ""),
                sep(),
                MenuItem { enabled: here, ..item("shelf_copy_here", &format!("Copy shelf here ({n})"), "") },
                MenuItem { enabled: here, ..item("shelf_move_here", &format!("Move shelf here ({n})"), "") },
                item("shelf_clip", "Copy shelf to clipboard", ""),
                sep(),
                item("side_shelf_remove", "Remove from shelf", ""),
                item("shelf_clear", "Clear shelf", ""),
            ];
            s.side_target = (path, kind);
            show_menu(s, ui, items, x, y, false);
            return true;
        }
        let mut items = vec![item("side_open", "Open", ""), item("side_tab", "Open in new tab", "")];
        if !crate::home::is_virtual(&path) {
            items.push(item("side_window", "Open in new window", ""));
        }
        if let Some(i) = crate::sidebar::bookmark_index(s, &path).filter(|_| kind == "bookmark") {
            let n = crate::sidebar::bookmarks(s).len();
            items.extend([
                sep(),
                MenuItem { enabled: i > 0, ..item("side_up", "Move up", "") },
                MenuItem { enabled: i + 1 < n, ..item("side_down", "Move down", "") },
                item("side_unmark", "Remove bookmark", ""),
            ]);
        } else if !crate::home::is_virtual(&path) && !crate::sidebar::is_bookmarked_path(s, &path) {
            items.extend([sep(), item("side_mark", "Add bookmark", "")]);
        }
        let drive = kind == "drive" || kind == "drive-eject";
        if drive && (kind == "drive-eject" || !crate::drives::is_system(&path)) {
            items.push(sep());
            if kind == "drive-eject" {
                items.push(item("side_eject", "Eject", ""));
            }
            if !crate::drives::is_system(&path) {
                items.push(item("side_format", "Format…", ""));
            }
        }
        s.side_target = (path, kind);
        show_menu(s, ui, items, x, y, false);
        true
    });
    if shown {
        later(|| with(|_, ui| ui.invoke_show_menu()));
    }
}

fn side_chosen(id: &str) {
    let (path, _) = with(|s, _| s.side_target.clone());
    if path.is_empty() {
        return;
    }
    match id {
        "side_shelf_open" => {
            if std::path::Path::new(&path).is_dir() {
                with(|_, ui| ui.invoke_go(path.as_str().into()));
            } else {
                crate::open_file(&path);
            }
        }
        "side_shelf_show" => crate::shelf::clicked(path.as_str().into()),
        "side_shelf_remove" => {
            crate::shelf::remove(&path);
            with(|s, ui| {
                crate::shelf::show(s, ui);
                probe(s, ui);
            });
        }
        "side_open" => with(|_, ui| ui.invoke_go(path.as_str().into())),
        "side_tab" => new_tab(path, false),
        "side_window" => crate::new_window(vec![path]),
        "side_mark" | "side_unmark" => with(|s, ui| {
            crate::sidebar::toggle_path(s, ui, &path);
            probe(s, ui);
        }),
        "side_up" | "side_down" => {
            if let Some(i) = with(|s, _| crate::sidebar::bookmark_index(s, &path)) {
                let i = i as i32;
                crate::sidebar::move_bookmark(i, if id == "side_up" { i - 1 } else { i + 2 });
            }
        }
        "side_eject" => crate::drives::eject_clicked(path.into()),
        "side_format" => crate::drives::format(path),
        _ => {}
    }
}

/// A command bar button, ☰, a menu bar title or the address bar's "…": its menu, under it.
pub fn bar_menu(kind: SharedString, x: f32, y: f32) {
    let shown = with(|s, ui| {
        if ui.get_dialog_shown() {
            return false;
        }
        let items = chrome::items(s, ui, &kind);
        if items.is_empty() {
            return false;
        }
        show_menu(s, ui, items, x, y, false);
        true
    });
    if shown {
        later(|| with(|_, ui| ui.invoke_show_menu()));
    }
}

/// The mouse came over entry i (or Right / Enter on it): its submenu opens; any other entry
/// closes an open one.
pub fn open_sub(i: i32, keyboard: bool) {
    with(|s, ui| {
        let items: Vec<MenuItem> = ui.get_menu_items().iter().collect();
        let Some(m) = usize::try_from(i).ok().and_then(|i| items.get(i)) else { return };
        if !m.submenu || !m.enabled {
            if !keyboard && ui.get_sub_shown() {
                ui.set_sub_shown(false);
                probe(s, ui);
            }
            return;
        }
        let subs = chrome::items(s, ui, &m.id);
        // where entry i starts: 4 px in, then 28 per entry and 9 per separator
        let y = 4.0 + items[..i as usize].iter().map(|m| if m.separator { 9.0 } else { 28.0 }).sum::<f32>();
        let first = first_enabled(&subs);
        ui.set_sub_items(ModelRc::new(VecModel::from(subs)));
        ui.set_sub_y(y - 4.0);
        ui.set_sub_focus(if keyboard { first } else { -1 });
        ui.set_sub_shown(true);
        probe(s, ui);
    })
}

pub fn sub_close() {
    with(|s, ui| {
        ui.set_sub_shown(false);
        probe(s, ui);
    })
}

/// Up or Down in the menu (or its open submenu): the next entry that can be chosen.
pub fn step(d: i32) {
    with(|_, ui| {
        let in_sub = ui.get_sub_shown();
        let items = if in_sub { ui.get_sub_items() } else { ui.get_menu_items() };
        let n = items.row_count() as i32;
        let mut i = if in_sub { ui.get_sub_focus() } else { ui.get_menu_focus() };
        if i < 0 && d < 0 {
            i = 0;
        }
        for _ in 0..n {
            i = (i + d).rem_euclid(n);
            if items.row_data(i as usize).is_some_and(|m| m.enabled && !m.separator) {
                if in_sub { ui.set_sub_focus(i) } else { ui.set_menu_focus(i) }
                return;
            }
        }
    });
}

pub fn closed() {
    with(|s, ui| probe(s, ui));
}

/// A menu entry (or its shortcut key) was chosen.
pub fn chosen(id: SharedString) {
    with(|s, ui| {
        crate::frame::unpeek(ui);
        probe(s, ui)
    });
    match id.as_str() {
        "open" => {
            let row = with(|s, ui| {
                let c = ui.get_current();
                if c >= 0 && s.sel.is_selected(c as usize) { Some(c) } else { s.sel.indices().next().map(|r| r as i32) }
            });
            if let Some(r) = row {
                activate(r);
            }
        }
        "open_tab" => {
            let dirs: Vec<String> = with(|s, _| selected(s).into_iter().filter(|(_, d)| *d).map(|(p, _)| p).collect());
            for d in dirs {
                new_tab(d, false);
            }
        }
        "open_window" => {
            let dirs: Vec<String> = with(|s, _| selected(s).into_iter().filter(|(_, d)| *d).map(|(p, _)| p).collect());
            if !dirs.is_empty() {
                crate::new_window(dirs);
            }
        }
        "new_window" => crate::new_window(vec![]),
        side if side.starts_with("side_") => side_chosen(side),
        "shelf_add" => with(|s, ui| {
            let paths: Vec<String> = selected(s).into_iter().map(|(p, _)| p).collect();
            if paths.is_empty() {
                return;
            }
            let added = crate::shelf::toggle(&paths);
            crate::shelf::show(s, ui);
            let n = crate::shelf::items().len();
            let text = if added { format!("On the shelf: {}", crate::files::items(n)) } else { format!("Taken off the shelf ({} left)", n) };
            crate::message(s, ui, text);
            probe(s, ui);
        }),
        "shelf_copy_here" | "shelf_move_here" => crate::shelf::bring_here(id == "shelf_move_here"),
        "shelf_clip" => with(|s, ui| {
            let list = crate::shelf::items();
            if clipboard::set_files(&list, false) {
                crate::message(s, ui, format!("Copied {} to the clipboard", crate::files::items(list.len())));
            }
            probe(s, ui);
        }),
        "shelf_clear" => with(|s, ui| {
            crate::shelf::clear();
            crate::shelf::show(s, ui);
            probe(s, ui);
        }),
        "tab_window" => {
            let folder = with(|s, _| s.folder.clone());
            crate::new_window(if folder.is_empty() { vec![] } else { vec![folder] });
        }
        "split_h" => crate::panes::split(crate::panes::Split::Side, false),
        "split_v" => crate::panes::split(crate::panes::Split::Stacked, false),
        "tab_split_h" => crate::panes::split(crate::panes::Split::Side, true),
        "tab_split_v" => crate::panes::split(crate::panes::Split::Stacked, true),
        "rotate_split" => crate::panes::rotate(),
        "unsplit" => crate::panes::unsplit(),
        "other_pane" => {
            if !crate::panes::activate(None, None) {
                crate::panes::tell("One pane: split it first (Ctrl+\\)");
            }
        }
        "move_tab" => crate::panes::move_tab(),
        "preview_play" => crate::look::play(),
        "open_with" => {
            if let Some((p, _)) = with(|s, _| selected(s).into_iter().find(|(_, d)| !d)) {
                shell::open_with(&p);
            }
        }
        "cut" => files::clip(true),
        "copy" => files::clip(false),
        "copy_path" => with(|s, ui| {
            let mut paths: Vec<String> = selected(s).into_iter().map(|(p, _)| p).collect();
            if paths.is_empty() && !s.folder.is_empty() && !crate::home::is_virtual(&s.folder) {
                paths.push(s.folder.clone());
            }
            if !paths.is_empty() {
                let ok = clipboard::set_text(&paths.join("\n"));
                message(s, ui, if ok { "Path copied".into() } else { "Couldn't use the clipboard (another program has it open)".into() });
                probe(s, ui);
            }
        }),
        "rename" => files::rename_start(),
        "delete" => files::delete(false),
        "extract_here" => extract(false),
        "extract_folder" => extract(true),
        "compress" => compress(),
        "explorer" => {
            let (first, folder) = with(|s, _| (selected(s).into_iter().next(), s.folder.clone()));
            match first {
                Some((p, _)) => shell::show_in_explorer(&p, true),
                None if !folder.is_empty() && !crate::home::is_virtual(&folder) => shell::show_in_explorer(&folder, false),
                None => {}
            }
        }
        "about" => with(|s, ui| {
            ui.set_dialog_about(true);
            files::tell(
                s,
                ui,
                "About Burrow",
                format!("Burrow {}", env!("BURROW_BUILD")),
                if env!("BURROW_STABLE").is_empty() {
                    "A fast, tabbed file manager for Windows. This is a nightly build: settings are shared with the other Burrows (%APPDATA%\\Burrow).".into()
                } else {
                    "A fast, tabbed file manager for Windows. Settings are in %APPDATA%\\Burrow.".into()
                },
            );
        }),
        "properties" => {
            let target = with(|s, _| selected(s).into_iter().next().map(|(p, _)| p).unwrap_or_else(|| s.folder.clone()));
            if !target.is_empty() && !crate::home::is_virtual(&target) {
                shell::properties(&target);
            }
        }
        "paste" => files::paste(Engine::Default),
        "paste_tc" => files::paste(Engine::TeraCopy),
        "paste_builtin" => files::paste(Engine::Builtin),
        "new_folder" => files::create(true),
        "new_file" => files::create(false),
        "refresh" => refresh(),
        "color_default" => set_folder_color(None),
        "tag_clear" => {
            let paths: Vec<String> = with(|s, _| selected(s).into_iter().map(|(p, _)| p).collect());
            crate::tags::clear(&paths);
        }
        t if t.starts_with("tag_") => toggle_tag(&t[4..]),
        c if c.starts_with("color_") => {
            if let Some(i) = c[6..].parse::<usize>().ok().filter(|&i| i < crate::folderpaint::COLORS.len()) {
                set_folder_color(Some(i));
            }
        }
        "hidden" => toggle_hidden(),
        "flat" => {
            let to = with(|s, _| match crate::flat::of_place(&s.folder) {
                Some(root) => root.to_string(),
                None => crate::flat::place(&s.folder),
            });
            request(to, Keep::default(), true, Undo::None, false);
        }
        "usage" => {
            let to = with(|s, _| match crate::usage::of_place(&s.folder) {
                Some(f) => f.to_string(),
                None => crate::usage::place(&s.folder),
            });
            request(to, Keep::default(), true, Undo::None, false);
        }
        "view_list" => crate::grid::set_mode(crate::grid::Mode::List),
        "view_thumbs" => crate::grid::set_mode(crate::grid::Mode::Thumbs),
        "view_river" => crate::grid::set_mode(crate::grid::Mode::River),
        "view_columns" => crate::grid::set_mode(crate::grid::Mode::Columns),
        "terminal" => {
            let folder = with(|s, _| s.folder.clone());
            if !folder.is_empty() && !crate::home::is_virtual(&folder) {
                shell::open_terminal(&folder);
            }
        }
        // the menus and keys of part 8.7
        "extract" => {
            // Ctrl+Shift+X and the Extract button: each archive into its own folder
            if with(|_, ui| ui.get_can_extract()) {
                extract(true);
            } else {
                with(|s, ui| {
                    if s.sel.count() > 0 {
                        message(s, ui, "Select an archive (zip, 7z, rar…) to extract".into());
                        probe(s, ui);
                    }
                });
            }
        }
        "delete_perm" => files::delete(true),
        "invert" => with(|s, ui| {
            s.sel.invert();
            sync_selection(s, ui);
        }),
        "home" => request(crate::home::HOME.into(), Keep::default(), true, Undo::None, false), // the Home page (as Explorer)
        "sort_0" | "sort_1" | "sort_2" | "sort_3" => crate::layout::sort(Some(Column::from_index(id[5..].parse().unwrap_or(0))), None),
        "sort_asc" => crate::layout::sort(None, Some(true)),
        "sort_desc" => crate::layout::sort(None, Some(false)),
        g if g.starts_with("group_") => {
            if let Some(g) = crate::group::Group::from_key(&g[6..]) {
                crate::layout::group_by(g);
            }
        }
        "folders_first" => crate::layout::toggle_folders_first(),
        "fit_columns" => crate::layout::toggle_fit(),
        "layout_all" => crate::layout::keep_for(true),
        "layout_here" => crate::layout::keep_for(false),
        "layout_shared" => crate::layout::use_shared(),
        "toolbar" => chrome::toggle_bar(false),
        "menubar" => chrome::toggle_bar(true),
        "sidebar" => with(|s, ui| {
            let on = !ui.get_sidebar_shown();
            ui.set_sidebar_shown(on);
            if s.settings.set("sidebar_shown", on) {
                crate::save_soon(s);
            }
            probe(s, ui);
        }),
        "fullscreen" => with(|_, ui| ui.window().set_fullscreen(!ui.window().is_fullscreen())),
        "preview_pane" => with(crate::columns::toggle_pane),
        "update" => crate::update::chosen(),
        "tool_rename" | "tool_dupes" | "tool_compare" | "tool_checksums" | "checksums" => crate::tools::chosen(id.as_str()),
        "settings" => crate::setpanel::toggle(),
        opt if opt.starts_with("setopt:") => crate::setpanel::pick_choice(opt),
        "ws_save" => with(|s, ui| {
            let text = match crate::workspaces::save(s) {
                Some(name) => format!("Saved workspace \u{201c}{name}\u{201d} (Go menu)"),
                None => "Couldn't save the workspace".into(),
            };
            crate::message(s, ui, text);
            probe(s, ui);
        }),
        ws if ws.starts_with("ws_forget:") => with(|s, ui| {
            let name = &ws["ws_forget:".len()..];
            if crate::workspaces::forget(name) {
                crate::message(s, ui, format!("Forgot workspace \u{201c}{name}\u{201d}"));
            }
            probe(s, ui);
        }),
        ws if ws.starts_with("ws_open:") => crate::open_workspace(&ws["ws_open:".len()..]),
        "bookmark" => with(|s, ui| {
            crate::sidebar::toggle(s, ui);
            probe(s, ui);
        }),
        "quit" => {
            // Exit (Ctrl+Q): Burrow ends, even when it's ready in the background
            crate::tools::close_all();
            with(crate::remember_window);
            let _ = slint::quit_event_loop();
        }
        "palette" => crate::palette::open(),
        "undo" => crate::undo::undo_last(),
        "integrate_folders" | "integrate_win_e" => with(|s, ui| {
            use crate::integration as i;
            let folders = id == "integrate_folders";
            let on = if folders { i::folders_command().is_none() } else { i::win_e_command().is_none() };
            let r = if folders { i::set_folders(on) } else { i::set_win_e(on) };
            match r {
                Ok(()) => {
                    let what = if folders { "Folders open in" } else { "Win+E opens" };
                    let text = if on { format!("{what} Burrow now") } else if folders { "Folders open in Explorer again".into() } else { "Win+E opens Explorer again".into() };
                    crate::message(s, ui, text);
                }
                Err(why) => crate::files::tell(s, ui, "Windows integration", "Not turned on".into(), why),
            }
            probe(s, ui);
        }),
        set if set.starts_with("set:") => {
            crate::palette::toggle_setting(&set[4..]);
            crate::setpanel::changed();
        }
        pick if pick.starts_with("pick:") || pick.starts_with("newtab:") => {
            crate::palette::pick(pick);
            crate::setpanel::changed();
        }
        other => {
            if let Some(c) = other.strip_prefix("col_").and_then(Column::from_key) {
                crate::layout::toggle_column(c);
            } else if let Some(path) = other.strip_prefix("go:") {
                request(path.to_string(), Keep::default(), true, Undo::None, false);
                return;
            }
            // the window's own commands (callbacks of their own): run outside `with`
            let ui = with(|_, ui| ui.clone_strong());
            match other {
                "new_tab" => ui.invoke_new_tab(),
                "reopen_tab" => ui.invoke_reopen_tab(),
                "close_tab" => ui.invoke_close_tab(ui.get_active_tab()),
                "next_tab" => ui.invoke_cycle_tab(1),
                "prev_tab" => ui.invoke_cycle_tab(-1),
                "back" => ui.invoke_back(),
                "forward" => ui.invoke_forward(),
                "up" => ui.invoke_up(),
                "select_all" => ui.invoke_select_all(),
                "address" => ui.invoke_start_address_edit(),
                _ => {}
            }
        }
    }
}

// ----- archives

fn extract(to_folder: bool) {
    let paths: Vec<String> = with(|s, _| selected(s).into_iter().filter(|(_, d)| !d).map(|(p, _)| p).collect());
    if paths.is_empty() {
        return;
    }
    let n = paths.len();
    let label = if n == 1 { format!("Extracting {}", fileops::file_name(&paths[0])) } else { format!("Extracting {n} archives") };
    run_archive(label, move |kind, exe| archive::extract_plan(kind, exe, &paths, to_folder));
}

fn compress() {
    let sel = with(|s, _| selected(s));
    let Some(&(_, first_is_dir)) = sel.first() else { return };
    let paths: Vec<String> = sel.into_iter().map(|(p, _)| p).collect();
    run_archive("Adding to archive".into(), move |kind, exe| archive::compress_plan(kind, exe, &paths, first_is_dir));
}

/// Runs the archiver on a thread: 7-Zip / NanaZip / WinRAR show their own window (the pill
/// stays until they close), tar.exe works without one. Then the folder is read again.
fn run_archive(label: String, plan: impl FnOnce(archive::Kind, &str) -> Start + Send + 'static) {
    let id = with(|s, ui| files::task_begin(s, ui, label, None));
    std::thread::spawn(move || {
        let errors: Vec<String> = match archive::tool() {
            None => vec!["No archiver was found (7-Zip, NanaZip, WinRAR or Windows' own tar).".into()],
            Some((kind, exe)) => match plan(kind, &exe) {
                Start::Window(commands) => commands
                    .iter()
                    .filter_map(|(exe, args, cwd)| match archive::spawn(exe, args, cwd) {
                        Ok(mut child) => {
                            let _ = child.wait();
                            None
                        }
                        Err(e) => Some(format!("{}: {e}", fileops::file_name(exe))),
                    })
                    .collect(),
                Start::Hidden(job) => job(),
            },
        };
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                files::task_end(s, ui, id);
                if !errors.is_empty() {
                    let lines: Vec<&str> = errors.iter().map(String::as_str).collect();
                    files::tell(s, ui, "Archive", "The archive couldn't be processed:".into(), files::list(&lines, 8));
                }
                probe(s, ui);
            });
            refresh();
        });
    });
}

/// Looks for the archiver early (on a thread), so the first right-click doesn't wait.
pub fn warm_up() {
    std::thread::spawn(|| {
        let _ = archive::tool();
    });
}

// ----- drag and drop

/// Another start handed us its folders: this window comes to the front (restored if it was
/// minimized).
pub fn bring_forward(ui: &MainWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
    if let Some(h) = hwnd(ui) {
        unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            SetForegroundWindow(h);
        }
    }
}

pub(crate) fn hwnd(ui: &MainWindow) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get() as HWND),
        _ => None,
    }
}

/// A name was dragged (from window point x, y): Windows carries the selection to wherever it's
/// let go, Explorer or another Burrow tab or window.
pub fn start_drag(x: f32, y: f32) {
    let paths = with(|s, _| files::selected_paths(s));
    drag_paths(paths, x, y);
}

/// Windows carries these files (from one folder) wherever they're let go.
pub fn drag_paths(paths: Vec<String>, x: f32, y: f32) {
    if paths.is_empty() {
        return;
    }
    later(move || {
        let (h, weak) = with(|s, ui| (hwnd(ui), s.ui.clone()));
        let Some(h) = h else { return };
        dnd::drag_out(h, &paths);
        // Windows kept the button's release to itself: tell the list it's up
        if let Some(ui) = weak.upgrade() {
            use slint::platform::{PointerEventButton, WindowEvent};
            let position = slint::LogicalPosition::new(x, y);
            ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        }
    });
}

/// Where files dragged to window point (x, y) would go, and how: the folder row under the
/// mouse, else the open folder; nothing for a folder into itself or where they already are.
/// Over the other pane (split panes), its folder or a folder row there: `other` is true.
fn drop_at(s: &State, ui: &MainWindow, paths: &[String], x: f32, y: f32, keys: u32, allowed: u32) -> Option<(i32, String, u32, bool)> {
    if paths.is_empty() || ui.get_dialog_shown() || ui.get_menu_shown() {
        return None;
    }
    let row = ui.invoke_drop_row_at(x, y);
    let (row, target, other) = if row >= -1 && !s.folder.is_empty() && !crate::home::is_virtual(&s.folder) && !ui.get_loading() {
        let target = match s.view.get(row.max(0) as usize) {
            Some(&i) if row >= 0 => s.entries[i].path(&s.folder),
            _ => s.folder.clone(),
        };
        (row, target, false)
    } else {
        // not over the list: perhaps over the other pane
        let (row, target) = crate::panes::drop_target(s, ui, x, y)?;
        (row, target, true)
    };
    if paths.iter().any(|p| fileops::is_inside(&target, p) || fileops::same_path(fileops::parent_of(p), &target)) {
        return None;
    }
    let effect = dnd::choose_effect(keys, allowed, fileops::same_volume(&paths[0], &target));
    (effect != dnd::DROPEFFECT_NONE).then_some((row, target, effect, other))
}

/// The window's icons (title bar, taskbar, Alt+Tab): the exe's own, built in by build.rs.
fn set_icon(h: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let module = GetWindowLongPtrW(h, GWLP_HINSTANCE) as windows_sys::Win32::Foundation::HINSTANCE;
        for (which, w, hgt) in [(ICON_BIG, SM_CXICON, SM_CYICON), (ICON_SMALL, SM_CXSMICON, SM_CYSMICON)] {
            let icon = LoadImageW(module, 1 as _, IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(hgt), LR_DEFAULTCOLOR);
            if !icon.is_null() {
                SendMessageW(h, WM_SETICON, which as usize, icon as isize);
            }
        }
    }
}

/// Makes the window take dropped files (called once the window exists).
pub fn accept_drops() {
    let Some(h) = with(|_, ui| hwnd(ui)) else {
        // not made yet: try again in a moment
        Timer::single_shot(Duration::from_millis(50), accept_drops);
        return;
    };
    set_icon(h);
    // screen pixels to the window's own (logical) points; the scale can change when the
    // window moves to another screen
    let point = move |ui: &MainWindow, sx: i32, sy: i32| {
        let mut p = POINT { x: sx, y: sy };
        unsafe { ScreenToClient(h, &mut p) };
        let scale = ui.window().scale_factor();
        (p.x as f32 / scale, p.y as f32 / scale)
    };
    dnd::register(
        h,
        dnd::Handler {
            over: Box::new(move |paths, sx, sy, keys, allowed| {
                with(|s, ui| {
                    let (x, y) = point(ui, sx, sy);
                    let found = drop_at(s, ui, paths, x, y, keys, allowed);
                    let live = found.as_ref().filter(|f| !f.3);
                    let other = found.as_ref().filter(|f| f.3);
                    ui.set_drop_row(live.map_or(-1, |f| f.0));
                    ui.set_other_drop(other.map_or(-2, |f| f.0));
                    found.map_or(dnd::DROPEFFECT_NONE, |f| f.2)
                })
            }),
            leave: Box::new(|| {
                with(|_, ui| {
                    ui.set_drop_row(-1);
                    ui.set_other_drop(-2);
                })
            }),
            drop: Box::new(move |paths, sx, sy, keys, allowed| {
                let found = with(|s, ui| {
                    ui.set_drop_row(-1);
                    ui.set_other_drop(-2);
                    let (x, y) = point(ui, sx, sy);
                    drop_at(s, ui, paths, x, y, keys, allowed)
                });
                let Some((_, target, effect, _)) = found else { return dnd::DROPEFFECT_NONE };
                let moving = effect == dnd::DROPEFFECT_MOVE;
                files::transfer(paths.to_vec(), target, moving, false, Engine::Default);
                // a move Burrow does itself: the source mustn't delete anything
                if moving { dnd::DROPEFFECT_NONE } else { effect }
            }),
        },
    );
}
