//! The window's chrome (part 8.7): the command bar, the address bar's breadcrumbs and its
//! folder completion, the menus behind ☰ (and the menu bar), and the keys that go with them.
//! As in the Python app, entries for parts not ported yet wait for those parts.

use burrow_core::listing;
use burrow_core::walk::join;

use super::*;
use crate::menu::{item, sep, sub};
use crate::{archive, clipboard};

/// A crumb's padding (its button) and the "›" between two.
const CRUMB_PAD: f32 = 12.0;
const CRUMB_SEP: f32 = 14.0;
/// The "…" button that holds the crumbs that don't fit (with its "›").
const CRUMB_MORE: f32 = 36.0;
/// At most this many folders are suggested while typing an address.
const SUGGEST: usize = 12;

#[derive(Default)]
pub struct Chrome {
    /// the open folder's crumbs: label, path, width
    crumbs: Vec<(String, String, f32)>,
    /// how many of the first crumbs are folded into "…"
    folded: usize,
    /// the address as last typed (suggestions for older text are dropped)
    typed: String,
    /// the last folder listed for suggestions, and its folders (typing on in it needs no disk)
    listed: Option<(String, Vec<String>)>,
}

// ----- breadcrumbs

/// A path as crumbs: (label, path). C:\Users\me -> C: › Users › me; \\pc\share\x ->
/// \\pc\share › x.
pub fn segments(path: &str) -> Vec<(String, String)> {
    if path.starts_with("::") {
        return vec![(folder::display_name(path), path.to_string())];
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty()).collect();
        if parts.len() < 2 {
            return vec![(path.to_string(), path.to_string())];
        }
        let mut cur = format!(r"\\{}\{}", parts[0], parts[1]);
        let mut v = vec![(cur.clone(), cur.clone())];
        for p in &parts[2..] {
            cur = join(&cur, p);
            v.push((p.to_string(), cur.clone()));
        }
        return v;
    }
    let mut parts = path.split('\\').filter(|p| !p.is_empty());
    let Some(drive) = parts.next() else { return vec![] };
    let mut cur = format!(r"{drive}\");
    let mut v = vec![(drive.to_string(), cur.clone())];
    for p in parts {
        cur = join(&cur, p);
        v.push((p.to_string(), cur.clone()));
    }
    v
}

/// How many of the first crumbs to fold so the rest fit in `avail` (the last always shows).
pub fn fold(widths: &[f32], avail: f32) -> usize {
    let mut used = 0.0;
    for i in (0..widths.len()).rev() {
        let w = widths[i] + if i > 0 { CRUMB_SEP } else { 0.0 };
        let room = if i > 0 { avail - CRUMB_MORE } else { avail };
        if used + w > room && i + 1 < widths.len() {
            return i + 1;
        }
        used += w;
    }
    0
}

/// The open folder changed: its crumbs.
pub fn set_crumbs(s: &mut State, ui: &MainWindow) {
    let segs = segments(&s.folder);
    let widths = shell::name_widths(segs.iter().map(|(l, _)| l.as_str()));
    s.chrome.crumbs = segs.into_iter().zip(widths).map(|((l, p), w)| (l, p, w + CRUMB_PAD)).collect();
    fit(s, ui);
}

/// The address bar's width changed (or the crumbs did): fold what doesn't fit.
pub fn fit(s: &mut State, ui: &MainWindow) {
    let widths: Vec<f32> = s.chrome.crumbs.iter().map(|c| c.2).collect();
    let folded = fold(&widths, ui.get_crumb_area_w() - 8.0);
    s.chrome.folded = folded;
    let shown: Vec<Crumb> = s.chrome.crumbs[folded..].iter().map(|(l, p, _)| Crumb { label: l.into(), path: p.into() }).collect();
    ui.set_crumbs(ModelRc::new(VecModel::from(shown)));
    ui.set_crumbs_folded(folded > 0);
}

pub fn resized() {
    with(|s, ui| {
        fit(s, ui);
        probe(s, ui);
    });
}

// ----- suggestions while typing an address

/// The folders in `dir` whose names start with `prefix` (lower case), as full paths.
fn suggest(dir: &str, names: &[String], prefix: &str) -> Vec<String> {
    names.iter().filter(|n| n.to_lowercase().starts_with(prefix)).take(SUGGEST).map(|n| join(dir, n)).collect()
}

fn show_suggestions(s: &mut State, ui: &MainWindow, typed: &str, mut list: Vec<String>) {
    if s.chrome.typed != typed || !ui.get_address_editing() {
        return; // typed on (or left the address bar) meanwhile
    }
    if list.len() == 1 && list[0].eq_ignore_ascii_case(typed) {
        list.clear(); // it's already there
    }
    ui.set_completions(ModelRc::new(VecModel::from(list.into_iter().map(SharedString::from).collect::<Vec<_>>())));
    ui.set_completion_focus(-1);
    probe(s, ui);
}

/// Text typed in the address bar: the folders it could go on to.
pub fn typed(text: SharedString) {
    with(|s, ui| crate::probe(s, ui)); // (the tests read what's typed)
    let t = text.to_string();
    let Some(cut) = t.rfind('\\') else {
        with(|s, ui| {
            s.chrome.typed = t.clone();
            show_suggestions(s, ui, &t, vec![]);
        });
        return;
    };
    let dir = folder::normalize(&folder::expand_vars(&t[..=cut], |n| std::env::var(n).ok()));
    let prefix = t[cut + 1..].to_lowercase();
    let hidden = with(|s, ui| {
        s.chrome.typed = t.clone();
        match &s.chrome.listed {
            Some((d, names)) if d.eq_ignore_ascii_case(&dir) => {
                let list = suggest(&dir, names, &prefix);
                show_suggestions(s, ui, &t, list);
                None
            }
            _ => Some(s.show_hidden),
        }
    });
    let Some(hidden) = hidden else { return };
    // the disk on a thread of its own (a sleeping drive, a slow share)
    std::thread::spawn(move || {
        let mut names: Vec<String> = listing::list_dir(&dir, hidden)
            .map(|items| items.into_iter().filter(|i| i.is_dir()).map(|i| i.name).collect())
            .unwrap_or_default();
        names.sort_by_cached_key(|n| listing::natural_key(n));
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                let list = suggest(&dir, &names, &prefix);
                s.chrome.listed = Some((dir, names));
                show_suggestions(s, ui, &t, list);
            })
        });
    });
}

/// Typing in the address bar began (F4, a click on the crumbs) or ended (Enter, Esc, a
/// click elsewhere).
pub fn focus_changed() {
    with(|s, ui| {
        if ui.get_address_focused() {
            probe(s, ui);
            return;
        }
        s.chrome.typed.clear();
        s.chrome.listed = None; // read again next time: folders come and go
        ui.set_completions(ModelRc::default());
        probe(s, ui);
    });
}

// ----- the command bar

/// Which buttons do something now (after every selection change).
pub fn sync_bar(s: &State, ui: &MainWindow) {
    let mut sel = s.sel.indices().filter_map(|r| s.view.get(r)).map(|&i| &s.entries[i]).peekable();
    let any = sel.peek().is_some();
    // inside an archive or an rclone remote: read only, nothing to cut, copy, rename or delete
    let read_only = crate::arcview::of_place(&s.folder).is_some() || crate::rclone::of_place(&s.folder).is_some();
    ui.set_has_selection(any && !read_only);
    let archives = any && sel.all(|e| !e.is_dir && archive::is_archive(&e.name));
    // never waits for the archiver to be looked for (it's found at start, on a thread)
    ui.set_can_extract(archives && archive::found().is_some());
}

/// The mouse came over the command bar: whether Paste can paste (the clipboard is only
/// looked at then, never polled).
pub fn bar_hover() {
    with(|_, ui| ui.set_paste_ok(clipboard::has_files()));
}

// ----- the menus

/// A menu's entries: the command bar's (new, sort, view), ☰ and the menu bar's (main, file,
/// edit, view_menu, go, tools), and the address bar's folded crumbs.
/// List, Thumbnails, River (the one showing checked).
fn views(s: &State) -> Vec<MenuItem> {
    use crate::grid::Mode;
    [("view_list", "List", "Ctrl+Shift+6", Mode::List), ("view_thumbs", "Thumbnails", "Ctrl+Shift+7", Mode::Thumbs), ("view_river", "River (photos)", "Ctrl+Shift+8", Mode::River), ("view_columns", "Columns", "Ctrl+Shift+L", Mode::Columns)]
        .into_iter()
        .map(|(id, text, keys, m)| MenuItem { checked: s.grid.mode == m, ..item(id, text, keys) })
        .collect()
}

pub fn items(s: &State, ui: &MainWindow, kind: &str) -> Vec<MenuItem> {
    let has_sel = s.sel.count() > 0;
    let on = |m: MenuItem, enabled: bool| MenuItem { enabled, ..m };
    let check = |m: MenuItem, checked: bool| MenuItem { checked, ..m };
    let paste = || {
        let ok = clipboard::has_files();
        vec![
            on(item("paste", "Paste", "Ctrl+V"), ok),
            on(item("paste_tc", "Paste with TeraCopy", "Ctrl+Shift+V"), ok),
            on(item("paste_builtin", "Paste with built-in copier", ""), ok),
        ]
    };
    let sort_col = s.layout.sort.col.index();
    let columns_view = s.grid.mode == crate::grid::Mode::Columns;
    match kind {
        "folder_color" => crate::menu::color_items(s),
        "tags" => crate::menu::tag_items(s),
        "new" => vec![item("new_folder", "New folder", "Ctrl+Shift+N"), item("new_file", "New text file", "")],
        "sort" => {
            let mut v: Vec<MenuItem> = [(0, "Name"), (3, "Date modified"), (2, "Type"), (1, "Size")]
                .into_iter()
                .map(|(c, t)| check(item(&format!("sort_{c}"), t, ""), sort_col == c))
                .collect();
            let asc = s.layout.sort.asc;
            v.extend([sep(), check(item("sort_asc", "Ascending", ""), asc), check(item("sort_desc", "Descending", ""), !asc)]);
            // Columns view keeps folders first (as Windows orders its columns)
            v.extend([sep(), on(check(item("folders_first", "Folders first", ""), s.layout.sort.folders_first || columns_view), !columns_view)]);
            // ...and isn't grouped
            v.push(on(sub("group", "Group by"), !columns_view));
            v
        }
        "group" => {
            let now = crate::layout::sort_now(s).group;
            let mut v: Vec<MenuItem> = crate::group::Group::ALL
                .into_iter()
                .map(|g| on(check(item(&format!("group_{}", g.key()), g.title(), ""), g == now), !columns_view))
                .collect();
            v.insert(1, sep());
            v
        }
        // a right-click on the list's column headers
        "header" => {
            let mut v: Vec<MenuItem> = Column::ALL
                .into_iter()
                .map(|c| on(check(item(&format!("col_{}", c.key()), c.title(), ""), s.layout.columns.contains(&c)), c != Column::Name))
                .collect();
            v.extend([
                sep(),
                check(item("folders_first", "Folders first", ""), s.layout.sort.folders_first),
                check(item("fit_columns", "Fit columns to content", ""), s.settings.bool("auto_fit_columns", false)),
                sep(),
                item("layout_all", "Save layout for all folders", ""),
                item("layout_here", "Save layout for this folder", ""),
            ]);
            if s.own_layout {
                v.push(item("layout_shared", "Use the shared layout here", ""));
            }
            v
        }
        "view" => {
            let mut v = views(s);
            v.extend([
                sep(),
                check(item("hidden", "Show hidden files", "Ctrl+H"), s.show_hidden),
                on(check(item("flat", "All files in subfolders (flat view)", ""), crate::flat::of_place(&s.folder).is_some()),
                crate::flat::of_place(&s.folder).is_some() || (!crate::home::is_virtual(&s.folder) && !s.folder.is_empty() && !folder::is_server(&s.folder))),
                on(check(item("usage", "Disk usage map", ""), crate::usage::of_place(&s.folder).is_some()),
                crate::usage::of_place(&s.folder).is_some() || (!crate::home::is_virtual(&s.folder) && !s.folder.is_empty() && !folder::is_server(&s.folder))),
                check(item("sidebar", "Places sidebar", "Alt+B"), ui.get_sidebar_shown()),
                check(item("preview_pane", "Preview pane", "Alt+P"), ui.get_pane_shown()),
            ]);
            v
        }
        "main" => vec![sub("file", "File"), sub("edit", "Edit"), sub("view_menu", "View"), sub("go", "Go"), sub("tools", "Tools")],
        "file" => vec![
            item("new_tab", "New tab", "Ctrl+T"),
            item("new_window", "New window", "Ctrl+N"),
            on(item("reopen_tab", "Reopen closed tab", "Ctrl+Shift+T"), !s.closed.is_empty()),
            sep(),
            item("new_folder", "New folder", "Ctrl+Shift+N"),
            item("new_file", "New text file", ""),
            sep(),
            item("close_tab", "Close tab", "Ctrl+W"),
            item("quit", "Exit", "Ctrl+Q"),
        ],
        "edit" => {
            let undo = crate::undo::label(s);
            let mut v = vec![
                on(item("undo", undo.as_deref().unwrap_or("Undo"), "Ctrl+Z"), undo.is_some()),
                sep(),
                on(item("cut", "Cut", "Ctrl+X"), has_sel),
                on(item("copy", "Copy", "Ctrl+C"), has_sel),
            ];
            v.extend(paste());
            v.extend([
                sep(),
                item("copy_path", "Copy path", "Ctrl+Shift+C"),
                sep(),
                on(item("rename", "Rename", "F2"), has_sel),
                on(item("delete", "Delete", "Del"), has_sel),
                on(item("delete_perm", "Delete permanently", "Shift+Del"), has_sel),
                sep(),
                item("select_all", "Select all", "Ctrl+A"),
                item("invert", "Invert selection", "Ctrl+I"),
            ]);
            v
        }
        "view_menu" => [
            views(s),
            vec![
                sep(),
                check(item("sidebar", "Places sidebar", "Alt+B"), ui.get_sidebar_shown()),
                check(item("preview_pane", "Preview pane", "Alt+P"), ui.get_pane_shown()),
                sep(),
            ],
            vec![
            check(item("hidden", "Show hidden files", "Ctrl+H"), s.show_hidden),
            on(check(item("flat", "All files in subfolders (flat view)", ""), crate::flat::of_place(&s.folder).is_some()),
                crate::flat::of_place(&s.folder).is_some() || (!crate::home::is_virtual(&s.folder) && !s.folder.is_empty() && !folder::is_server(&s.folder))),
                on(check(item("usage", "Disk usage map", ""), crate::usage::of_place(&s.folder).is_some()),
                crate::usage::of_place(&s.folder).is_some() || (!crate::home::is_virtual(&s.folder) && !s.folder.is_empty() && !folder::is_server(&s.folder))),
            sep(),
            item("refresh", "Refresh", "F5"),
            sep(),
            check(item("toolbar", "Toolbar", ""), ui.get_command_bar()),
            check(item("menubar", "Menu bar", ""), ui.get_menubar_shown()),
            check(item("fullscreen", "Full screen", "F11"), ui.window().is_fullscreen()),
            sep(),
            item("palette", "Command palette", "Ctrl+Shift+P"),
            sep(),
            check(item("split_h", "Split side by side", "Ctrl+\\"), s.split == crate::panes::Split::Side),
            check(item("split_v", "Split stacked", "Ctrl+Shift+\\"), s.split == crate::panes::Split::Stacked),
            on(item("rotate_split", "Rotate split", "Ctrl+Alt+\\"), s.other.is_some()),
            on(item("unsplit", "Single pane", ""), s.other.is_some()),
            on(item("other_pane", "Next pane", "F6"), s.other.is_some()),
            item("move_tab", "Move tab to next pane", "Ctrl+Alt+M"),
            sep(),
            on(item("preview_play", "Play the selected video or music", ""), ui.get_preview_playable() && ui.get_pane_shown() && !ui.get_preview_playing()),
            ],
        ]
        .concat(),
        "go" => vec![
            on(item("back", "Back", "Alt+Left"), s.history.can_back()),
            on(item("forward", "Forward", "Alt+Right"), s.history.can_forward()),
            on(item("up", "Up", "Alt+Up"), crate::home::up_of(&s.folder).is_some()),
            item("home", "Home", "Alt+Home"),
            sep(),
            check(item("bookmark", "Bookmark this folder", "Ctrl+B"), crate::sidebar::is_bookmarked(s)),
            item("address", "Edit address", "Ctrl+L"),
            sep(),
            on(item("next_tab", "Next tab", "Ctrl+Tab"), s.tabs.len() > 1),
            on(item("prev_tab", "Previous tab", "Ctrl+Shift+Tab"), s.tabs.len() > 1),
        ]
        .into_iter()
        .chain(crate::workspaces::menu_items(s))
        .collect(),
        "tools" => vec![
            item("terminal", "Open terminal here", ""),
            item("explorer", "Show in Explorer", ""),
            item("properties", "Properties", "Alt+Enter"),
            sep(),
            item("tool_rename", "Bulk rename…", ""),
            item("tool_dupes", "Find duplicates…", ""),
            item("tool_compare", "Compare & sync…", ""),
            item("tool_checksums", "Checksums…", ""),
            sep(),
            check(item("integrate_folders", "Open folders in Burrow", ""), crate::integration::folders_command().is_some()),
            check(item("integrate_win_e", "Win+E opens Burrow", ""), crate::integration::win_e_command().is_some()),
            sep(),
            item("settings", "Settings…", "Ctrl+,"),
            item("about", "About Burrow", ""),
            item("update", &crate::update::menu_label(s), ""),
        ],
        "crumbs" => s.chrome.crumbs[..s.chrome.folded].iter().map(|(l, p, _)| item(&format!("go:{p}"), l, "")).collect(),
        _ => vec![],
    }
}

/// The toolbar or the menu bar shown or hidden (kept in settings.json, as the Python app does).
pub fn toggle_bar(menubar: bool) {
    with(|s, ui| {
        let (key, now) = if menubar {
            ui.set_menubar_shown(!ui.get_menubar_shown());
            ("show_menu_bar", ui.get_menubar_shown())
        } else {
            ui.set_command_bar(!ui.get_command_bar());
            ("command_bar", ui.get_command_bar())
        };
        if s.settings.set(key, now) {
            save_soon(s);
        }
        probe(s, ui);
    })
}

/// For the probe: the address bar.
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let mut crumbs: Vec<&str> = s.chrome.crumbs[s.chrome.folded..].iter().map(|c| c.0.as_str()).collect();
    if s.chrome.folded > 0 {
        crumbs.insert(0, "…");
    }
    let completions: Vec<String> = ui.get_completions().iter().map(|c| c.to_string()).collect();
    format!(
        "crumbs={}\naddress_editing={}\naddress={}\ncompletions={}\ntoolbar={}\nmenubar={}\nsidebar={}\n",
        crumbs.join("|"),
        ui.get_address_editing() as u8,
        ui.get_address(),
        completions.join("|"),
        ui.get_command_bar() as u8,
        ui.get_menubar_shown() as u8,
        ui.get_sidebar_shown() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crumbs() {
        let labels = |p: &str| segments(p).into_iter().map(|(l, _)| l).collect::<Vec<_>>();
        assert_eq!(labels(r"C:\Users\me"), ["C:", "Users", "me"]);
        assert_eq!(segments(r"C:\Users\me")[1].1, r"C:\Users");
        assert_eq!(segments(r"C:\")[0].1, r"C:\");
        assert_eq!(labels(r"\\pc\share\a"), [r"\\pc\share", "a"]);
        assert_eq!(segments(r"\\pc\share\a")[1].1, r"\\pc\share\a");
        // everything fits; then the first ones fold, the last always shows
        assert_eq!(fold(&[30.0, 50.0, 60.0], 500.0), 0);
        assert_eq!(fold(&[30.0, 50.0, 60.0], 150.0), 2);
        assert_eq!(fold(&[30.0, 50.0, 600.0], 100.0), 2);
    }
}
