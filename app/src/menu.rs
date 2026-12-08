//! The mouse's ways to act on files (part 8.6): Burrow's own right-click menu (kept short on
//! purpose, as in the Python app), archives, and drag and drop with Explorer and between tabs.

use burrow_core::walk::join;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;

use super::*;
use crate::archive::{self, Start};
use crate::files::{Engine, later};
use crate::{clipboard, dnd, fileops};

// ----- the menu

fn item(id: &str, text: &str, keys: &str) -> MenuItem {
    MenuItem { id: id.into(), text: text.into(), keys: keys.into(), enabled: true, checked: false, separator: false }
}

fn sep() -> MenuItem {
    MenuItem { separator: true, ..item("", "", "") }
}

/// The selected items: path, and whether it's a folder.
fn selected(s: &State) -> Vec<(String, bool)> {
    s.sel.indices().filter_map(|r| s.view.get(r)).map(|&i| (join(&s.folder, &s.entries[i].name), s.entries[i].is_dir)).collect()
}

fn file_items(s: &State, sel: &[(String, bool)]) -> Vec<MenuItem> {
    let mut v = vec![item("open", "Open", "Enter")];
    if sel.iter().any(|(_, d)| *d) {
        v.push(item("open_tab", "Open in new tab", "Ctrl+Enter"));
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
    v.extend([sep(), item("explorer", "Show in Explorer", ""), item("properties", "Properties", "Alt+Enter")]);
    v
}

fn background_items(s: &State) -> Vec<MenuItem> {
    let can_paste = clipboard::has_files();
    let mut v = vec![];
    for (id, text, keys) in [("paste", "Paste", "Ctrl+V"), ("paste_tc", "Paste with TeraCopy", "Ctrl+Shift+V"), ("paste_builtin", "Paste with built-in copier", "")] {
        v.push(MenuItem { enabled: can_paste, ..item(id, text, keys) });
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
        if ui.get_dialog_shown() || s.folder.is_empty() {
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
        let items = if sel.is_empty() { background_items(s) } else { file_items(s, &sel) };
        let first = items.iter().position(|m| m.enabled && !m.separator).map_or(-1, |i| i as i32);
        ui.set_menu_items(ModelRc::new(VecModel::from(items)));
        ui.set_menu_x(x);
        ui.set_menu_y(y);
        ui.set_menu_focus(if keyboard { first } else { -1 });
        ui.set_menu_shown(true);
        probe(s, ui);
        true
    });
    if shown {
        later(|| with(|_, ui| ui.invoke_show_menu()));
    }
}

/// Up or Down in the menu: the next entry that can be chosen (round the end).
pub fn step(d: i32) {
    with(|_, ui| {
        let items = ui.get_menu_items();
        let n = items.row_count() as i32;
        let mut i = ui.get_menu_focus();
        if i < 0 && d < 0 {
            i = 0;
        }
        for _ in 0..n {
            i = (i + d).rem_euclid(n);
            if items.row_data(i as usize).is_some_and(|m| m.enabled && !m.separator) {
                ui.set_menu_focus(i);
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
    with(|s, ui| probe(s, ui));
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
        "open_with" => {
            if let Some((p, _)) = with(|s, _| selected(s).into_iter().find(|(_, d)| !d)) {
                shell::open_with(&p);
            }
        }
        "cut" => files::clip(true),
        "copy" => files::clip(false),
        "copy_path" => with(|s, ui| {
            let mut paths: Vec<String> = selected(s).into_iter().map(|(p, _)| p).collect();
            if paths.is_empty() && !s.folder.is_empty() {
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
                None if !folder.is_empty() => shell::show_in_explorer(&folder, false),
                None => {}
            }
        }
        "properties" => {
            let target = with(|s, _| selected(s).into_iter().next().map(|(p, _)| p).unwrap_or_else(|| s.folder.clone()));
            if !target.is_empty() {
                shell::properties(&target);
            }
        }
        "paste" => files::paste(Engine::Default),
        "paste_tc" => files::paste(Engine::TeraCopy),
        "paste_builtin" => files::paste(Engine::Builtin),
        "new_folder" => files::create(true),
        "new_file" => files::create(false),
        "refresh" => refresh(),
        "hidden" => toggle_hidden(),
        "terminal" => {
            let folder = with(|s, _| s.folder.clone());
            if !folder.is_empty() {
                shell::open_terminal(&folder);
            }
        }
        _ => {}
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

fn hwnd(ui: &MainWindow) -> Option<HWND> {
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
fn drop_at(s: &State, ui: &MainWindow, paths: &[String], x: f32, y: f32, keys: u32, allowed: u32) -> Option<(i32, String, u32)> {
    if paths.is_empty() || s.folder.is_empty() || ui.get_dialog_shown() || ui.get_loading() || ui.get_menu_shown() {
        return None;
    }
    let row = ui.invoke_drop_row_at(x, y);
    if row < -1 {
        return None; // not over the list
    }
    let target = match s.view.get(row.max(0) as usize) {
        Some(&i) if row >= 0 => join(&s.folder, &s.entries[i].name),
        _ => s.folder.clone(),
    };
    if paths.iter().any(|p| fileops::is_inside(&target, p) || fileops::same_path(fileops::parent_of(p), &target)) {
        return None;
    }
    let effect = dnd::choose_effect(keys, allowed, fileops::same_volume(&paths[0], &target));
    (effect != dnd::DROPEFFECT_NONE).then_some((row, target, effect))
}

/// Makes the window take dropped files (called once the window exists).
pub fn accept_drops() {
    let Some(h) = with(|_, ui| hwnd(ui)) else {
        // not made yet: try again in a moment
        Timer::single_shot(Duration::from_millis(50), accept_drops);
        return;
    };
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
                    ui.set_drop_row(found.as_ref().map_or(-1, |f| f.0));
                    found.map_or(dnd::DROPEFFECT_NONE, |f| f.2)
                })
            }),
            leave: Box::new(|| with(|_, ui| ui.set_drop_row(-1))),
            drop: Box::new(move |paths, sx, sy, keys, allowed| {
                let found = with(|s, ui| {
                    ui.set_drop_row(-1);
                    let (x, y) = point(ui, sx, sy);
                    drop_at(s, ui, paths, x, y, keys, allowed)
                });
                let Some((_, target, effect)) = found else { return dnd::DROPEFFECT_NONE };
                let moving = effect == dnd::DROPEFFECT_MOVE;
                files::transfer(paths.to_vec(), target, moving, false, Engine::Default);
                // a move Burrow does itself: the source mustn't delete anything
                if moving { dnd::DROPEFFECT_NONE } else { effect }
            }),
        },
    );
}
