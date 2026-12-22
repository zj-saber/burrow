//! Burrow, the Rust version (part 8 of core/PROGRESS.md, built up in small parts).
//!
//! The window thread never waits on a disk: folders are read on a background thread and the
//! result comes back as a message; a newer request always wins over an older one still
//! waiting (a sleeping USB disk, an unreachable share). The open folder is watched and read
//! again when it changes.
#![windows_subsystem = "windows"]

mod archive;
mod chrome;
mod clipboard;
mod columns;
mod crash;
mod dirsizes;
mod dnd;
mod drives;
mod everything;
mod fileops;
mod files;
mod find;
mod folder;
mod gitstatus;
mod arcview;
mod rclone;
mod media;
mod flat;
mod usage;
mod foldercolor;
mod frame;
mod folderpaint;
mod grid;
mod group;
mod handoff;
mod home;
mod instance;
mod integration;
mod look;
mod layout;
mod rows;
mod imgsize;
mod menu;
mod network;
mod officedoc;
mod palette;
mod panes;
mod quickaccess;
mod peektext;
mod peek;
mod peekarchive;
mod highlight;
mod selection;
mod setpanel;
mod settings;
mod tags;
mod shell;
mod shelf;
mod sidebar;
mod themes;
mod thumbs;
mod tray;
mod tools;
mod undo;
mod update;
mod watch;
mod workspaces;
mod winprev;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use burrow_core::listing::{self, ListError};
use folder::{Column, Entry, History};
use selection::Selection;
use settings::Settings;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

slint::include_modules!();

/// How long a folder may take before the list says "Loading…" (quick folders never flicker).
const LOADING_AFTER: Duration = Duration::from_millis(200);
/// Changes in the open folder are gathered for this long, then it's read once.
const REFRESH_EVERY: Duration = Duration::from_millis(if LITE { 1000 } else { 250 });

/// Burrow Lite (build.ps1 lite): optionally drawn by the GPU (its lite_gpu switch), no
/// shadows or row hover, no folder sizes from Everything, folder colors, Cloud or Network in
/// the sidebar or update check at start, the folder watched at most once a second, and the
/// preview pane off, standard spacing and 100% text at start. It shares the settings file
/// (what it leaves out isn't written there) but not the instance (its own pipe), and never
/// touches the start-with-Windows entry.
pub const LITE: bool = cfg!(feature = "lite");
/// How long a message stays in the status bar before the counts come back.
const MESSAGE_FOR: Duration = Duration::from_secs(6);
/// Opening more files than this at once needs a smaller selection (as Explorer asks).
const OPEN_AT_ONCE: usize = 15;
/// Settings are written this long after the last change (and when the window closes).
const SAVE_AFTER: Duration = Duration::from_millis(800);

#[derive(Clone, Copy, PartialEq)]
enum Undo {
    None,
    Back,
    Forward,
}

/// What to select once a folder shows: names (lower-case), and which one is current.
#[derive(Default, Clone)]
struct Keep {
    current: Option<String>,
    selected: HashSet<String>,
}

impl Keep {
    fn one(name: &str) -> Keep {
        Keep { current: Some(name.to_lowercase()), selected: HashSet::from([name.to_lowercase()]) }
    }
}

struct Pending {
    path: String,
    keep: Keep,
    record: bool,
    undo: Undo,
    /// re-reading the open folder (F5, a change, hidden files): keeps the scroll position
    refresh: bool,
}

/// A tab that isn't showing: what it showed, kept as it was. (The showing tab's place in
/// `State::tabs` is empty: its folder lives in State itself.)
#[derive(Default)]
struct Tab {
    folder: String,
    entries: Vec<Entry>,
    filter: String,
    history: History,
    space: Option<(u64, u64)>,
    keep: Keep,
    scroll: f32,
    /// a folder it was on its way to (or one restored at start, not read yet): opened when
    /// the tab shows
    opening: Option<String>,
    /// List, Thumbnails or River
    mode: grid::Mode,
}

/// What a tab that just showed needs next.
enum Shown {
    Open(String),
    Refresh,
}

enum Loaded {
    Folder(Vec<Entry>, Option<(u64, u64)>),
    Home(home::Data),
    Usage(usage::Data),
    File,
    Missing,
    Error(String),
}

struct State {
    ui: slint::Weak<MainWindow>,
    folder: String,
    /// every entry of the folder, sorted
    entries: Vec<Entry>,
    /// the entries shown (filtered), as indexes into `entries`; row i of the list is view[i]
    view: Vec<usize>,
    sel: Selection,
    filter: String,
    rows: Rc<rows::Rows>,
    images: HashMap<String, slint::Image>,
    history: History,
    /// the open folder's column layout (its own, or the shared one) and its sort
    layout: layout::Layout,
    own_layout: bool,
    /// a synced folder: the Status column shows
    in_cloud: bool,
    /// "Fit columns to content": the widths fitted to this folder
    fit: HashMap<Column, f32>,
    /// the header's columns after Name
    cols: Rc<VecModel<ColInfo>>,
    show_hidden: bool,
    space: Option<(u64, u64)>,
    message: Option<String>,
    generation: u64,
    pending: Option<Pending>,
    watcher: Option<(String, watch::Watcher)>,
    loading_timer: Timer,
    refresh_timer: Timer,
    message_timer: Timer,
    tabs: Vec<Tab>,
    active: usize,
    /// what each tab shows (its title and folder); the session saved is these folders
    tab_rows: Rc<VecModel<TabData>>,
    /// closed tabs' folders, for Ctrl+Shift+T
    closed: Vec<String>,
    settings: Settings,
    save_timer: Timer,
    files: files::Files,
    chrome: chrome::Chrome,
    find: find::Find,
    grid: grid::Grid,
    columns: columns::Columns,
    sidebar: sidebar::Sidebar,
    update: update::Update,
    palette: palette::Palette,
    look: look::Look,
    drives: drives::Drives,
    undos: undo::Undos,
    /// what was cut (Ctrl+X), lower-case: drawn faded until it's pasted or Esc
    cut: HashSet<String>,
    /// each folder left in this session: what was selected there and how far it was scrolled
    places_seen: HashMap<String, (Keep, f32)>,
    /// another window (Ctrl+N): the session and the window's place are the first window's
    extra: bool,
    /// split panes: how, which side the live pane is on (0 left or top), and the other pane
    split: panes::Split,
    pane: usize,
    other: Option<panes::Other>,
    /// the sidebar entry whose menu is open: path, kind
    side_target: (String, String),
    /// ready in the background (tray icon; closing hides the window): the first window only
    background: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `f` with the state and the window. Never call into Slint in a way that could call
/// back into here while inside (setting properties and models is fine).
fn with<R>(f: impl FnOnce(&mut State, &MainWindow) -> R) -> R {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().expect("state not set up");
        let ui = s.ui.upgrade().expect("window gone");
        f(s, &ui)
    })
}

/// Reads a folder (on a background thread). Type names, icons and name widths are worked out
/// here too, so the window thread only copies what it's given.
fn load(path: &str, show_hidden: bool, how: folder::Sort) -> Loaded {
    if path == home::HOME {
        return Loaded::Home(home::read());
    }
    // the disk usage map (usage.rs): the folder's items with their sizes
    if let Some(folder) = usage::of_place(path) {
        return match usage::read(folder, show_hidden) {
            Ok(d) => Loaded::Usage(d),
            Err(e) => Loaded::Error(e),
        };
    }
    // a tag's list: everything with that tag, each from its own folder; flat view: every file
    // under a folder
    let tagged = tags::of_place(path).map(tags::items);
    let flat = || flat::of_place(path).map(|root| flat::items(root, show_hidden));
    if let Some(list) = tagged.or_else(flat) {
        let kinds = &shell::KINDS;
        let mut entries: Vec<Entry> = list
            .into_iter()
            .map(|(parent, item)| {
                let mut e = Entry::new(item, |ext, dir| kinds.type_name(ext, dir));
                e.place = parent;
                e
            })
            .collect();
        prepare(&mut entries);
        folder::sort(&mut entries, how);
        return Loaded::Folder(entries, None);
    }
    // an rclone remote (rclone.rs): rclone lists the folder
    if let Some((remote, inner)) = rclone::of_place(path) {
        return match rclone::items(&remote, &inner) {
            Ok(items) => folder_of(items, None, how),
            Err(e) => Loaded::Error(e),
        };
    }
    // inside an archive (arcview.rs): its listing, read once
    if let Some((archive, inner)) = arcview::of_place(path) {
        return match arcview::items(archive, inner) {
            Ok(items) => folder_of(items, None, how),
            Err(e) => Loaded::Error(e),
        };
    }
    // a computer on the network (\\name): its shared folders
    if folder::is_server(path) {
        return match shell::shares(path) {
            Ok(names) => {
                let items = names.into_iter().map(|name| listing::Item { name, attrs: 0x10, size: 0, mtime: 0.0, ctime: 0.0, atime: 0.0 }).collect();
                folder_of(items, None, how)
            }
            Err(e) => Loaded::Error(e),
        };
    }
    // a network drive Windows remembers but isn't connected to: connected again first, as
    // Explorer does (with the saved sign-in, or Windows' sign-in box)
    if let Some(m) = network::disconnected(path) {
        if let Err(why) = network::reconnect(&m) {
            return Loaded::Error(why);
        }
        let _ = slint::invoke_from_event_loop(drives::reread); // the sidebar shows it connected
    }
    match listing::list_dir(path, show_hidden) {
        Ok(items) => folder_of(items, shell::disk_space(path), how),
        Err(e) => {
            let p = std::path::Path::new(path);
            if p.is_file() {
                Loaded::File
            } else if !p.exists() {
                Loaded::Missing
            } else {
                Loaded::Error(match e {
                    ListError::Os(code) => shell::os_message(code),
                    ListError::BadName => "A name in this folder can't be read".to_string(),
                })
            }
        }
    }
}

fn folder_of(items: Vec<listing::Item>, space: Option<(u64, u64)>, how: folder::Sort) -> Loaded {
    let kinds = &shell::KINDS;
    let mut entries: Vec<Entry> = items.into_iter().map(|i| Entry::new(i, |ext, dir| kinds.type_name(ext, dir))).collect();
    prepare(&mut entries);
    folder::sort(&mut entries, how);
    Loaded::Folder(entries, space)
}

/// Icons looked up (cached) and names measured, off the window's thread.
fn prepare(entries: &mut [Entry]) {
    let mut seen = HashSet::new();
    for e in entries.iter() {
        if seen.insert(shell::icon_key(&e.ext, e.is_dir)) {
            shell::KINDS.icon(&e.ext, e.is_dir);
        }
    }
    let widths = shell::name_widths(entries.iter().map(|e| e.name.as_str()));
    for (e, w) in entries.iter_mut().zip(widths) {
        e.name_w = w;
    }
}

/// Asks for a folder; the answer arrives in `loaded`.
fn request(path: String, keep: Keep, record: bool, undo: Undo, refresh: bool) {
    let path = if home::is_home(&path) { home::HOME.to_string() } else { rclone::canonical(arcview::canonical(path)) };
    let (generation, hidden, how) = with(|s, ui| {
        s.generation += 1;
        let generation = s.generation;
        if !refresh {
            ui.set_address(address_of(&path).into());
            let name = folder::display_name(&path);
            s.loading_timer.start(TimerMode::SingleShot, LOADING_AFTER, move || {
                with(|s, ui| {
                    if s.generation == generation && s.pending.is_some() {
                        ui.set_loading_text(format!("Loading {name}…").into());
                        ui.set_loading(true);
                        probe(s, ui);
                    }
                })
            });
        }
        s.pending = Some(Pending { path: path.clone(), keep, record, undo, refresh });
        // sorted as that folder's layout says
        let (lay, _) = layout::for_folder(&s.settings, &path);
        let how = layout::sort_in(s.grid.mode, lay.sort);
        (generation, s.show_hidden, how)
    });
    std::thread::spawn(move || {
        shell::init_com();
        let result = load(&path, hidden, how);
        let _ = slint::invoke_from_event_loop(move || loaded(generation, result));
    });
}

fn loaded(generation: u64, result: Loaded) {
    // what to do next, decided inside `with` and done outside it
    enum Next {
        Nothing,
        Request(String),
        Open(String),
        Select(String, String),
    }
    let next = with(|s, ui| {
        if s.generation != generation {
            return Next::Nothing; // a newer request took over
        }
        let Some(p) = s.pending.take() else { return Next::Nothing };
        s.loading_timer.stop();
        ui.set_loading(false);
        let result = match result {
            Loaded::Home(data) => {
                home::show(ui, data);
                Loaded::Folder(vec![], None)
            }
            Loaded::Usage(data) => {
                usage::show(ui, data);
                Loaded::Folder(vec![], None)
            }
            r => r,
        };
        ui.set_usage_shown(usage::of_place(&p.path).is_some() && matches!(result, Loaded::Folder(..)));
        match result {
            Loaded::Home(_) | Loaded::Usage(_) => unreachable!(),
            Loaded::Folder(mut entries, space) => {
                let new_folder = !s.folder.eq_ignore_ascii_case(&p.path);
                if p.refresh && !new_folder && s.find.searched {
                    return Next::Nothing; // the list shows search results, not the folder
                }
                if p.record && new_folder && !s.folder.is_empty() {
                    let from = s.folder.clone();
                    s.history.visit(&from);
                }
                if new_folder && !s.folder.is_empty() && !s.find.searched {
                    // where we were here, for coming back
                    if s.places_seen.len() > 500 {
                        s.places_seen.clear();
                    }
                    let scroll = if s.grid.mode.tiled() { ui.get_grid_y() } else { ui.get_list_y() };
                    s.places_seen.insert(s.folder.to_lowercase(), (keep_now(s, ui), scroll));
                }
                if new_folder {
                    look::close_in(s, ui);
                    s.filter.clear(); // a filter belongs to the folder it was typed in
                    find::stop(s);
                    ui.set_filter(SharedString::new());
                    ui.set_find_open(false);
                    s.message = None; // an old message is about somewhere else
                    s.message_timer.stop();
                    thumbs::drop_queue();
                }
                if !new_folder {
                    // folder sizes already known stay (no flicker while fresh ones come)
                    let known: HashMap<&str, u64> = s.entries.iter().filter(|e| e.sized && e.place.is_empty()).map(|e| (e.name.as_str(), e.size)).collect();
                    for e in entries.iter_mut().filter(|e| e.is_dir) {
                        if let Some(&n) = known.get(e.name.as_str()) {
                            e.size = n;
                            e.sized = true;
                        }
                    }
                }
                s.folder = p.path.clone();
                s.entries = entries;
                sidebar::visited(s, ui);
                layout::adopt(s, &p.path);
                if s.settings.bool("everything_sizes", true) && !LITE && !home::is_virtual(&p.path) {
                    dirsizes::request(p.path.clone());
                }
                sidebar::drive_space(ui, &p.path, space);
                s.space = space;
                show_chrome(s, ui);
                let row = tab_data(&p.path);
                s.tab_rows.set_row_data(s.active, row);
                session_changed(s);
                let old_current = ui.get_current();
                // back in a folder seen before: as it was left (unless told what to select)
                let seen = if new_folder { s.places_seen.get(&p.path.to_lowercase()).cloned() } else { None };
                let keep = match &seen {
                    Some((k, _)) if p.keep.current.is_none() && p.keep.selected.is_empty() => k.clone(),
                    _ => p.keep.clone(),
                };
                show(s, ui, &keep, if p.refresh { old_current } else { 0 });
                if !p.refresh {
                    match seen {
                        Some((_, y)) if s.grid.mode.tiled() => ui.set_grid_y(y),
                        Some((_, y)) => ui.set_list_y(y),
                        None => ui.invoke_scroll_top(),
                    }
                    ui.invoke_show_row(ui.get_current());
                }
                watch(s);
                grid::read_shapes(s);
                if !s.filter.is_empty() && !p.refresh {
                    find::filter_changed(s);
                }
                probe(s, ui);
                Next::Nothing
            }
            Loaded::File if !p.refresh => {
                if !ui.get_address_focused() {
                    ui.set_address(address_of(&s.folder).into());
                }
                probe(s, ui);
                match folder::parent(&p.path) {
                    Some(dir) => Next::Select(dir, folder::display_name(&p.path)),
                    None => Next::Open(p.path),
                }
            }
            Loaded::Missing | Loaded::File if p.refresh || s.folder.is_empty() => {
                // the open folder was deleted or renamed (or the start folder is gone):
                // go to the nearest one that's still there
                match folder::parent(&p.path).filter(|_| !s.folder.is_empty()) {
                    Some(up) => Next::Request(up),
                    None => {
                        let home = shell::home();
                        if home.eq_ignore_ascii_case(&p.path) { Next::Nothing } else { Next::Request(home) }
                    }
                }
            }
            Loaded::Missing | Loaded::File => {
                fail(s, ui, p.undo, &p.path, format!("Can't find {}", p.path));
                Next::Nothing
            }
            Loaded::Error(msg) if s.folder.is_empty() => {
                message(s, ui, format!("Can't open {}: {msg}", p.path));
                let home = shell::home();
                if home.eq_ignore_ascii_case(&p.path) { Next::Nothing } else { Next::Request(home) }
            }
            Loaded::Error(msg) => {
                fail(s, ui, p.undo, &p.path, format!("Can't open {}: {msg}", p.path));
                Next::Nothing
            }
        }
    });
    match next {
        Next::Nothing => {}
        Next::Request(path) => request(path, Keep::default(), false, Undo::None, true),
        Next::Open(path) => open_file(&path),
        Next::Select(dir, name) => request(dir, Keep::one(&name), true, Undo::None, false),
    }
}

/// Watches the open folder (and stops watching the one before).
fn watch(s: &mut State) {
    if s.watcher.as_ref().map(|(w, _)| !w.eq_ignore_ascii_case(&s.folder)).unwrap_or(true) {
        s.watcher = None; // stop watching the old folder first
        if !s.folder.is_empty() && !home::is_virtual(&s.folder) {
            let w = watch::Watcher::new(&s.folder, || {
                let _ = slint::invoke_from_event_loop(changed);
            });
            s.watcher = Some((s.folder.clone(), w));
        }
    }
}

/// The address bar, title and buttons for the open folder.
fn show_chrome(s: &mut State, ui: &MainWindow) {
    chrome::set_crumbs(s, ui);
    let path = s.folder.as_str();
    ui.set_folder(path.into());
    ui.set_address(address_of(path).into());
    ui.set_window_title(if path.is_empty() { "Burrow".into() } else { format!("{} — Burrow", folder::display_name(path)).into() });
    ui.set_can_back(s.history.can_back());
    ui.set_can_forward(s.history.can_forward());
    ui.set_can_up(home::up_of(path).is_some());
}

/// What the address bar says for a place: its path (Home by name).
fn address_of(path: &str) -> String {
    if home::is_virtual(path) { folder::display_name(path) } else { path.to_string() }
}

fn open_file(path: &str) {
    if let Err(e) = shell::open(path) {
        with(|s, ui| message(s, ui, format!("Can't open {path}: {e}")));
    }
}

/// A folder couldn't be opened: stay where we are, and undo the back/forward step.
fn fail(s: &mut State, ui: &MainWindow, undo: Undo, path: &str, msg: String) {
    match undo {
        Undo::Back => {
            s.history.forward(path);
        }
        Undo::Forward => {
            s.history.back(path);
        }
        Undo::None => {}
    }
    ui.set_can_back(s.history.can_back());
    ui.set_can_forward(s.history.can_forward());
    if !ui.get_address_focused() {
        ui.set_address(address_of(&s.folder).into()); // (never under the user's typing)
    }
    message(s, ui, msg);
    probe(s, ui);
}

/// The open folder changed: read it again, at most every REFRESH_EVERY.
fn changed() {
    with(|s, _| {
        if !s.refresh_timer.running() {
            s.refresh_timer.start(TimerMode::SingleShot, REFRESH_EVERY, refresh);
        }
    });
}

fn refresh() {
    foldercolor::forget();
    let busy = with(|s, _| s.pending.as_ref().is_some_and(|p| !p.refresh));
    if busy {
        return; // a folder is being opened: it will be read fresh anyway
    }
    if with(|s, _| s.find.searched) {
        find::run(); // look again (a change, F5, hidden files)
        return;
    }
    let (path, keep) = with(|s, ui| (s.folder.clone(), keep_now(s, ui)));
    if !path.is_empty() {
        request(path, keep, false, Undo::None, true);
    }
}

/// A row's icon: a folder colored by Burrow shows its color, others their type's icon.
fn entry_image(s: &mut State, folder: &str, e: &folder::Entry, size: shell::IconSize) -> slint::Image {
    if e.is_dir {
        if let Some(c) = foldercolor::color_of(&e.path(folder), e.attrs) {
            return foldercolor::image(c, size);
        }
    }
    image(s, &e.ext, e.is_dir, size)
}

fn image(s: &mut State, ext: &str, is_dir: bool, size: shell::IconSize) -> slint::Image {
    let key = format!("{}@{size:?}", shell::icon_key(ext, is_dir));
    if let Some(i) = s.images.get(&key) {
        return i.clone();
    }
    let img = shell::KINDS.icon_at(ext, is_dir, size).map(|r| r.image()).unwrap_or_default();
    s.images.insert(key, img.clone());
    img
}

/// The current row and the selected rows, by name, to find them again after a change.
/// The rows drawn again as they are (what's faded changed), selection and scroll kept.
/// Before ejecting a drive: a tab showing a folder there moves to Home (an open folder keeps
/// the drive busy). True if it had to.
fn leave_drive(root: &str) -> bool {
    let here = with(|s, _| s.folder.to_lowercase().starts_with(&root.to_lowercase()));
    if here {
        request(shell::home(), Keep::default(), true, Undo::None, false);
    }
    here
}

/// The folder read again (something in it changed), `name` selected.
/// Goes to a folder with one item selected (the tools' "show it").
fn go_selecting(folder: String, name: &str) {
    request(folder, Keep::one(name), true, Undo::None, false);
}

fn refresh_selecting(folder: String, name: &str) {
    request(folder, Keep::one(name), false, Undo::None, true);
}

fn redraw_rows(s: &mut State, ui: &MainWindow) {
    let keep = keep_now(s, ui);
    let current = ui.get_current();
    show(s, ui, &keep, current);
}

fn keep_now(s: &State, ui: &MainWindow) -> Keep {
    let name = |i: usize| s.view.get(i).map(|&e| s.entries[e].name.to_lowercase());
    Keep {
        current: usize::try_from(ui.get_current()).ok().and_then(name),
        selected: s.sel.indices().filter_map(name).collect(),
    }
}

/// Shows the folder's entries (already sorted) that match the filter, selecting what `keep`
/// names; with nothing to keep, the row at `fallback` is current and selected.
fn show(s: &mut State, ui: &MainWindow, keep: &Keep, fallback: i32) {
    // search results already match (Everything's own syntax, several words…)
    let needle = if s.find.searched { String::new() } else { s.filter.to_lowercase() };
    s.view = (0..s.entries.len()).filter(|&i| folder::matches(&s.entries[i].name, &needle)).collect();
    let n = s.view.len();
    s.sel.reset(n);
    let mut current = None;
    for (row, &e) in s.view.iter().enumerate() {
        let lower = s.entries[e].name.to_lowercase();
        if keep.selected.contains(&lower) {
            s.sel.set(row, true);
        }
        if keep.current.as_deref() == Some(lower.as_str()) {
            current = Some(row);
        }
    }
    let current = current.unwrap_or_else(|| (fallback.max(0) as usize).min(n.saturating_sub(1)));
    if n > 0 && s.sel.count() == 0 {
        s.sel.only(current);
    }
    let size = shell::IconSize::for_px(s.grid.icon_px);
    s.in_cloud = layout::synced(s);
    // the columns in the layout: dates and marks are made only for the rows on screen
    // (rows.rs); one type name shared by every file of that type
    let has = |c: Column| s.layout.columns.contains(&c);
    let ext = has(Column::Ext);
    let want = [(Column::Modified, rows::MODIFIED), (Column::Created, rows::CREATED), (Column::Accessed, rows::ACCESSED), (Column::Attrs, rows::ATTRS)]
        .into_iter()
        .filter(|(c, _)| has(*c))
        .fold(if has(Column::Status) && s.in_cloud { rows::STATUS } else { 0 }, |w, (_, bit)| w | bit)
        | if has(Column::Length) || has(Column::Dims) || has(Column::Bitrate) { rows::MEDIA } else { 0 }
        | if has(Column::Git) { rows::GIT } else { 0 };
    gitstatus::ensure(&s.folder, has(Column::Git));
    let mut paths = vec![];
    let view = std::mem::take(&mut s.view);
    let entries = std::mem::take(&mut s.entries);
    let here = s.folder.clone();
    let flat_root = flat::of_place(&here);
    let mut kinds: HashMap<&str, SharedString> = HashMap::new();
    let mut meta = Vec::with_capacity(view.len());
    let tag_store = tags::store();
    let show_tags = s.settings.bool("show_tags", true);
    let rows: Vec<RowData> = view
        .iter()
        .enumerate()
        .map(|(row, &i)| {
            let e = &entries[i];
            let media = want & rows::MEDIA != 0 && !e.is_dir && media::is_media(&e.ext.to_lowercase());
            meta.push(rows::Meta { mtime: e.mtime, ctime: e.ctime, atime: e.atime, attrs: e.attrs, is_dir: e.is_dir, media });
            if want & rows::MEDIA != 0 {
                paths.push(if media { e.path(&here) } else { String::new() });
            }
            // its color tags: up to three dots after the name
            let ids = if show_tags { tag_store.get(&e.path(&here)) } else { &[] };
            let dot = |k: usize| ids.get(k).map(|t| tags::color(t)).unwrap_or_default();
            RowData {
                tag_n: ids.len().min(3) as i32,
                tag1: dot(0),
                tag2: dot(1),
                tag3: dot(2),
                name: e.name.as_str().into(),
                size: if e.is_dir && !e.sized { SharedString::new() } else { folder::human_size(e.size).into() },
                kind: kinds.entry(e.type_name.as_str()).or_insert_with(|| e.type_name.as_str().into()).clone(),
                ext: if ext { e.ext.as_str().into() } else { SharedString::new() },
                icon: entry_image(s, &here, e, size),
                is_dir: e.is_dir,
                // hidden, or cut (to be moved): drawn dimmed
                dim: e.attrs & 0x2 != 0 || (!s.cut.is_empty() && s.cut.contains(&e.path(&s.folder).to_lowercase())),
                selected: s.sel.is_selected(row),
                name_w: e.name_w,
                place: match flat_root {
                    Some(root) => flat::shown_place(root, &e.place).into(),
                    None => e.place.as_str().into(),
                },
                ..Default::default()
            }
        })
        .collect();
    drop(kinds);
    drop(tag_store);
    let heads = group::heads(view.iter().map(|&i| entries[i].group.as_ref().map(|g| &g.2)));
    s.view = view;
    s.entries = entries;
    s.rows.set(rows, meta, paths, want, heads);
    ui.set_lines_gen(ui.get_lines_gen().wrapping_add(1));
    ui.set_current(if n == 0 { -1 } else { current as i32 });
    ui.set_sort_col(s.layout.sort.col.index());
    ui.set_sort_asc(s.layout.sort.asc);
    layout::fit(s);
    layout::show_cols(s, ui);
    update_status(s, ui);
    files::after_show(s, ui);
    grid::layout(s, ui);
    columns::update(s, ui);
}

/// After the selection changed: redraws only the rows whose state changed.
fn sync_selection(s: &mut State, ui: &MainWindow) {
    let sel = &s.sel;
    s.rows.set_selected(|i| sel.is_selected(i));
    grid::tiles(s, ui);
    columns::current_changed(s, ui);
    look::fill(s, ui);
    update_status(s, ui);
    probe(s, ui);
}

/// "1,234 items" (or "12 of 1,234 items (filtered)"), what's selected, and the drive's space.
fn update_status(s: &mut State, ui: &MainWindow) {
    let (shown, total) = (s.view.len(), s.entries.len());
    let mut parts = vec![];
    if let Some(t) = find::status(s) {
        parts.push(t);
    } else if s.folder == home::HOME {
        parts.push(home::status(ui));
    } else if total > 0 {
        let items = if total == 1 { "item" } else { "items" };
        parts.push(if shown == total {
            format!("{} {items}", folder::thousands(total))
        } else {
            format!("{} of {} {items} (filtered)", folder::thousands(shown), folder::thousands(total))
        });
    }
    let selected: Vec<&Entry> = s.sel.indices().filter_map(|r| s.view.get(r)).map(|&i| &s.entries[i]).collect();
    if !selected.is_empty() {
        let mut t = format!("{} selected", folder::thousands(selected.len()));
        let files: Vec<&&Entry> = selected.iter().filter(|e| !e.is_dir).collect();
        if !files.is_empty() {
            t.push_str(&format!(" · {}", folder::human_size(files.iter().map(|e| e.size).sum())));
        }
        parts.push(t);
    }
    if s.show_hidden {
        parts.push("hidden files shown".into());
    }
    let counts = parts.join("     ");
    ui.set_status(s.message.clone().unwrap_or(counts).into());
    let space = match s.space {
        Some((free, total)) if total > 0 => format!("{} free of {}", folder::human_size(free), folder::human_size(total)),
        _ => String::new(),
    };
    let right = match gitstatus::summary(&s.folder) {
        Some(g) if space.is_empty() => g,
        Some(g) => format!("{g}     {space}"),
        None => space,
    };
    ui.set_status_right(right.into());
    chrome::sync_bar(s, ui);
}

/// A message in the status bar for a while; then the counts come back.
fn message(s: &mut State, ui: &MainWindow, text: String) {
    s.message = Some(text);
    update_status(s, ui);
    s.message_timer.start(TimerMode::SingleShot, MESSAGE_FOR, || {
        with(|s, ui| {
            s.message = None;
            update_status(s, ui);
        })
    });
}

fn current_name(s: &State, ui: &MainWindow) -> Option<String> {
    let i = usize::try_from(ui.get_current()).ok()?;
    s.view.get(i).map(|&e| s.entries[e].name.clone())
}

/// Type-to-filter: shows only names containing the text; the first match becomes current.
fn set_filter(s: &mut State, ui: &MainWindow, text: String, keep: Keep) {
    s.filter = text;
    ui.set_filter(s.filter.as_str().into());
    if s.filter.is_empty() {
        ui.set_find_open(false);
    }
    find::filter_changed(s);
    show(s, ui, &keep, 0);
    ui.invoke_show_row(ui.get_current());
    probe(s, ui);
}

/// For tests (BURROW_PROBE=<file>): what the window shows, written after every change.
fn probe(s: &State, ui: &MainWindow) {
    let Ok(mut file) = std::env::var("BURROW_PROBE") else { return };
    if s.extra {
        file.push_str(".extra"); // another window (Ctrl+N) has a probe of its own
    }
    let raw = s.rows.raw();
    let names: Vec<String> = raw.iter().map(|r| r.name.to_string()).collect();
    let selected: Vec<String> = raw.iter().filter(|r| r.selected).map(|r| r.name.to_string()).collect();
    let sizes: Vec<String> = raw.iter().map(|r| r.size.to_string()).collect();
    drop(raw);
    let text = format!(
        "folder={}\ntabs={}\nactive={}\nitems={}\ncurrent={}\nselected={}\nfilter={}\nfind_open={}\nhidden={}\nloading={}\nstatus={}\nstatus_right={}\nnames={}\nsizes={}\n{}{}{}{}{}{}{}{}{}{}{}{}{}{}menu={}\nend=1\n",
        s.folder,
        s.tab_rows.iter().map(|t| t.path.to_string()).collect::<Vec<_>>().join("|"),
        s.active,
        names.len(),
        current_name(s, ui).unwrap_or_default(),
        selected.join("|"),
        s.filter,
        ui.get_find_open() as u8,
        s.show_hidden as u8,
        ui.get_loading() as u8,
        ui.get_status(),
        ui.get_status_right(),
        names.join("|"),
        sizes.join("|"),
        find::probe_lines(s),
        grid::probe_lines(s, ui),
        columns::probe_lines(s, ui),
        layout::probe_lines(s, ui),
        files::probe_lines(s, ui),
        chrome::probe_lines(s, ui),
        sidebar::probe_lines(ui) + &shelf::probe_lines() + &workspaces::probe_lines(s) + &gitstatus::probe_lines(),
        files::cut_lines(s),
        update::probe_lines(ui),
        palette::probe_lines(s, ui) + &setpanel::probe_lines(ui),
        look::probe_lines(s, ui) + &tools::probe_lines(s) + &panes::probe_lines(s, ui) + &format!("tray={}\nwindow_shown={}\ncolored={}\npreview_layout={}\n", tray::shown() as u8, ui.window().is_visible() as u8, colored_line(s), ui.get_preview_layout()),
        undo::probe_lines(s, ui),
        integration::probe_lines(),
        drives::probe_lines(s) + &home::probe_lines(ui) + &tagged_line(s) + &usage::probe_lines(ui),
        menu_line(ui),
    );
    // written in place (a rename fails while a test has the file open); the last line tells
    // a reader it got all of it
    let _ = std::fs::write(&file, text);
}

/// For the probe: the rows with tags, as name:red+blue.
fn tagged_line(s: &State) -> String {
    let store = tags::store();
    let v: Vec<String> = s
        .view
        .iter()
        .filter_map(|&i| {
            let e = &s.entries[i];
            let t = store.get(&e.path(&s.folder));
            (!t.is_empty()).then(|| format!("{}:{}", e.name, t.join("+")))
        })
        .collect();
    format!("tagged={}\n", v.join("|"))
}

/// For the probe: the folders shown with a color, as name:Color.
fn colored_line(s: &State) -> String {
    s.view
        .iter()
        .filter_map(|&i| s.entries.get(i))
        .filter(|e| e.is_dir)
        .filter_map(|e| foldercolor::color_of(&e.path(&s.folder), e.attrs).map(|c| format!("{}:{}", e.name, folderpaint::COLORS[c].0)))
        .collect::<Vec<_>>()
        .join("|")
}

/// For the probe: the menu's entries ("!" before one that's greyed, "|" a separator, "*" after
/// one that's checked), then " > " and the open submenu's.
fn menu_line(ui: &MainWindow) -> String {
    if !ui.get_menu_shown() {
        return String::new();
    }
    let line = |items: ModelRc<MenuItem>| {
        let v: Vec<String> = items
            .iter()
            .map(|m| {
                if m.separator {
                    return "|".to_string();
                }
                format!("{}{}{}", if m.enabled { "" } else { "!" }, m.id, if m.checked { "*" } else { "" })
            })
            .collect();
        v.join(",")
    };
    let mut text = line(ui.get_menu_items());
    if ui.get_sub_shown() {
        text = format!("{text} > {}", line(ui.get_sub_items()));
    }
    text
}

/// Ctrl+H, or the menu: hidden files on or off.
fn toggle_hidden() {
    with(|s, _| {
        s.show_hidden = !s.show_hidden;
        if s.settings.set("show_hidden", s.show_hidden) {
            save_soon(s);
        }
        panes::refresh(s);
    });
    refresh();
}

/// Ctrl+N, "Open in new window": another window on `paths` (none: where new tabs open), a
/// little below and right of this one.
/// Go ▸ a workspace: a window of its own, with the workspace's tabs and panes.
fn open_workspace(name: &str) {
    let arg = format!("{}{name}", workspaces::ARG);
    new_window(vec![arg]);
}

fn new_window(paths: Vec<String>) {
    with(|s, ui| {
        let w = ui.window();
        let (p, z) = (w.position(), w.size());
        let off = (32.0 * w.scale_factor()) as i32;
        let at = (!w.is_maximized() && !w.is_fullscreen()).then(|| [p.x + off, p.y + off, z.width as i32, z.height as i32]);
        if let Err(e) = instance::open_window(&paths, at) {
            message(s, ui, format!("Couldn't open a new window: {e}"));
            probe(s, ui);
        }
    });
}

/// Enter or a double-click on a row: the selection if the row is part of it, else just the
/// row. Folders open here (the first of them), files open in their apps.
fn activate(row: i32) {
    let (dirs, files, too_many, inside) = with(|s, ui| {
        let row = row as usize;
        let browse = s.settings.bool("browse_archives", true) && !home::is_virtual(&s.folder);
        let rows: Vec<usize> = if s.sel.is_selected(row) { s.sel.indices().collect() } else { vec![row] };
        let mut dirs = vec![];
        let mut files = vec![];
        for r in rows {
            if let Some(&i) = s.view.get(r) {
                let e = &s.entries[i];
                let path = e.path(&s.folder);
                if e.is_dir {
                    dirs.push(path)
                } else if browse && arcview::is_browsed(&e.name) {
                    dirs.push(arcview::place(&path, "")) // an archive opens as a folder
                } else {
                    files.push(path)
                }
            }
        }
        let too_many = files.len() > OPEN_AT_ONCE;
        if too_many {
            message(s, ui, format!("{} files selected: select {OPEN_AT_ONCE} or fewer to open them at once", files.len()));
        }
        let remote = rclone::of_place(&s.folder).is_some();
        (dirs, files, too_many, arcview::of_place(&s.folder).map(|(a, _)| a.to_string()).or(remote.then(String::new)))
    });
    if !too_many {
        for f in files {
            match &inside {
                // a file inside an archive: unpacked alone, then opened
                Some(archive) => {
                    let archive = archive.clone();
                    let remote = rclone::of_place(&f);
                    let inner = arcview::of_place(&f).map(|(_, i)| i.to_string()).unwrap_or_default();
                    let shown = remote.as_ref().map_or(inner.as_str(), |(_, i)| i.as_str()).rsplit(['\\', '/']).next().unwrap_or_default().to_string();
                    with(|s, ui| message(s, ui, format!("{} {shown}…", if remote.is_some() { "Downloading" } else { "Unpacking" })));
                    std::thread::spawn(move || {
                        // from a remote: downloaded; from an archive: unpacked
                        let r = match remote {
                            Some((r, i)) => rclone::fetch(&r, &i),
                            None => arcview::extract_one(&archive, &inner),
                        };
                        let _ = slint::invoke_from_event_loop(move || match r {
                            Ok(p) => {
                                with(|s, ui| message(s, ui, String::new()));
                                open_file(&p);
                            }
                            Err(e) => with(|s, ui| message(s, ui, e)),
                        });
                    });
                }
                None => open_file(&f),
            }
        }
    }
    if let Some(d) = dirs.into_iter().next() {
        request(d, Keep::default(), true, Undo::None, false);
    }
}

// ----- tabs

fn tab_data(path: &str) -> TabData {
    TabData { title: folder::display_name(path).into(), path: path.into() }
}

/// The folder a new tab opens (Settings' choice, else your user folder).
fn new_tab_path(s: &State) -> String {
    home_or_setting(&s.settings)
}

fn home_or_setting(settings: &Settings) -> String {
    let p = settings.string("new_tab_path");
    if home::is_home(&p) {
        home::HOME.into()
    } else if p.is_empty() || p.starts_with("::") {
        shell::home()
    } else {
        p
    }
}

/// Puts the showing tab away (its folder, list, selection and scroll), leaving State empty.
/// Whatever it was loading is dropped: a folder it was opening is opened when it shows again.
fn stash(s: &mut State, ui: &MainWindow) {
    look::stop_pane(s, ui);
    let keep = keep_now(s, ui);
    let opening = s.pending.take().filter(|p| !p.refresh).map(|p| p.path);
    s.generation += 1;
    s.loading_timer.stop();
    s.refresh_timer.stop();
    ui.set_loading(false);
    s.watcher = None;
    s.message = None;
    s.message_timer.stop();
    find::stop(s);
    ui.set_find_open(false);
    let a = s.active;
    s.tabs[a] = Tab {
        folder: std::mem::take(&mut s.folder),
        entries: std::mem::take(&mut s.entries),
        filter: std::mem::take(&mut s.filter),
        history: std::mem::take(&mut s.history),
        space: s.space.take(),
        keep,
        scroll: if s.grid.mode.tiled() { ui.get_grid_y() } else { ui.get_list_y() },
        opening,
        mode: s.grid.mode,
    };
    s.view.clear();
}

/// Shows tab `s.active` as it was put away; says what it needs next (read its folder
/// again, as it may have changed meanwhile, or open the folder it was on its way to).
fn unstash(s: &mut State, ui: &MainWindow) -> Shown {
    let t = std::mem::take(&mut s.tabs[s.active]);
    s.folder = t.folder;
    s.entries = t.entries;
    s.filter = t.filter;
    s.history = t.history;
    s.space = t.space;
    s.grid.mode = t.mode;
    ui.set_view_mode(t.mode.index());
    // the folder's layout now (another tab may have changed the shared one)
    let f = s.folder.clone();
    layout::adopt(s, &f);
    let how = layout::sort_now(s);
    folder::sort(&mut s.entries, how);
    ui.set_active_tab(s.active as i32);
    ui.set_filter(s.filter.as_str().into());
    show_chrome(s, ui);
    show(s, ui, &t.keep, 0);
    if !s.grid.mode.tiled() {
        ui.set_list_y(t.scroll);
    } else {
        ui.set_grid_y(t.scroll);
        grid::tiles(s, ui);
    }
    watch(s);
    grid::read_shapes(s);
    if !s.filter.is_empty() {
        find::filter_changed(s); // its search, again
    }
    probe(s, ui);
    match t.opening {
        Some(p) => {
            ui.set_address(p.as_str().into());
            Shown::Open(p)
        }
        None if s.folder.is_empty() => Shown::Open(new_tab_path(s)),
        None => Shown::Refresh,
    }
}

fn after_shown(next: Shown) {
    match next {
        Shown::Open(p) => request(p, Keep::default(), true, Undo::None, false),
        Shown::Refresh => refresh(),
    }
}

/// The tabs' folders are the session restored at the next start.
fn session_changed(s: &mut State) {
    if s.extra {
        return;
    }
    // with split panes: the left or top pane's tabs, and the panes in `pane_layout`
    let (tabs, current, panes) = panes::session(s);
    let split = if panes.is_null() { "" } else { panes["o"].as_str().unwrap_or("") }.to_string();
    let a = s.settings.set("session_tabs", tabs);
    let b = s.settings.set("session_current", current as i64);
    let c = s.settings.set("pane_layout", panes);
    let d = s.settings.set("split", split);
    if a || b || c || d {
        save_soon(s);
    }
}

/// The window's place and size (`rs_window`: x, y, width, height in physical px, maximized),
/// kept when it closes. While maximized, the size it had before is kept.
fn remember_window(s: &mut State, ui: &MainWindow) {
    if s.extra {
        return;
    }
    let w = ui.window();
    let max = w.is_maximized();
    let mut v: Vec<i64> = s.settings.value("rs_window").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
    if !max || v.len() != 5 {
        let (p, z) = (w.position(), w.size());
        v = vec![p.x as i64, p.y as i64, z.width as i64, z.height as i64, 0];
    }
    v[4] = max as i64;
    s.settings.set("rs_window", v);
}

/// ...and given back before the window shows (a place on a screen no longer there isn't).
fn restore_window(settings: &Settings, ui: &MainWindow) {
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
    let Some(v) = settings.value("rs_window").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_i64()).collect::<Vec<_>>()) else { return };
    let [x, y, w, h, max] = v[..] else { return };
    if w >= 300 && h >= 200 {
        ui.window().set_size(slint::PhysicalSize::new(w as u32, h as u32));
    }
    let on_screen = unsafe { !MonitorFromPoint(windows_sys::Win32::Foundation::POINT { x: (x + 40) as i32, y: (y + 10) as i32 }, MONITOR_DEFAULTTONULL).is_null() };
    if on_screen {
        ui.window().set_position(slint::PhysicalPosition::new(x as i32, y as i32));
    }
    if max != 0 {
        ui.window().set_maximized(true);
    }
}

fn save_soon(s: &mut State) {
    s.save_timer.start(TimerMode::SingleShot, SAVE_AFTER, || {
        with(|s, _| {
            let _ = s.settings.save();
        })
    });
}

/// The window closes (its ✕, Alt+F4, its last tab): Burrow ends, or, ready in the
/// background, the window hides (its session saved) and Burrow waits in the tray.
fn close_window() {
    tools::close_all();
    let (background, ui) = with(|s, ui| {
        remember_window(s, ui);
        if s.background {
            session_changed(s);
            let _ = s.settings.save();
        }
        (s.background, ui.clone_strong())
    });
    if background {
        // (outside `with`: hiding can move the focus, which calls back in)
        let _ = ui.hide();
        files::later(trim_memory);
    } else {
        let _ = slint::quit_event_loop();
    }
}

/// Hidden in the tray: the memory Windows lent it goes back (it comes back as it's used).
fn trim_memory() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    with(|s, ui| {
        s.images.clear();
        s.places_seen.clear();
        probe(s, ui); // (hidden now)
    });
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

/// The tray icon: open the window, a new tab in it, or quit.
fn tray_command(c: tray::Command) {
    match c {
        tray::Command::Open => show_window(&with(|_, ui| ui.clone_strong())),
        tray::Command::NewTab => {
            let (p, ui) = with(|s, ui| (new_tab_path(s), ui.clone_strong()));
            show_window(&ui);
            new_tab(p, true);
        }
        tray::Command::Quit => {
            tools::close_all();
            with(remember_window);
            let _ = slint::quit_event_loop();
        }
    }
}

/// The window shown (it may be hidden in the tray) and brought to the front.
fn show_window(ui: &MainWindow) {
    let _ = ui.show();
    menu::bring_forward(ui);
    files::later(|| with(|s, ui| probe(s, ui))); // (shown now)
}

/// The background switch, from the palette: the tray icon and starting with Windows follow.
fn background_changed(s: &mut State, on: bool) {
    if s.extra {
        return;
    }
    s.background = on && s.settings.bool("single_instance", true);
    if s.background {
        tray::start(tray_command);
    } else {
        tray::stop();
    }
    let on = s.background;
    if !LITE {
        std::thread::spawn(move || {
            let _ = integration::set_start_with_windows(on);
        });
    }
}

/// Opens a tab after the showing one: shown at once, or left behind it (read when it shows).
/// Another start's folders (one window): each a tab here, the last one shown; this window
/// comes forward either way.
fn arrived(paths: Vec<String>) {
    let paths: Vec<String> = paths.iter().map(|p| folder::normalize(p)).filter(|p| !p.is_empty()).collect();
    let n = paths.len();
    for (i, p) in paths.into_iter().enumerate() {
        new_tab(p, i + 1 == n);
    }
    show_window(&with(|_, ui| ui.clone_strong()));
}

fn new_tab(path: String, activate: bool) {
    let go = with(|s, ui| {
        let at = s.active + 1;
        s.tab_rows.insert(at, tab_data(&path));
        let mode = grid::Mode::from_name(&s.settings.string("view_mode"));
        if activate {
            stash(s, ui);
            s.tabs.insert(at, Tab::default());
            s.active = at;
            s.grid.mode = mode;
            ui.set_view_mode(mode.index());
            ui.set_active_tab(at as i32);
            ui.set_filter(SharedString::new());
            show_chrome(s, ui);
            show(s, ui, &Keep::default(), 0);
            ui.invoke_focus_list();
        } else {
            s.tabs.insert(at, Tab { opening: Some(path.clone()), mode, ..Tab::default() });
        }
        session_changed(s);
        probe(s, ui);
        activate
    });
    if go {
        request(path, Keep::default(), false, Undo::None, false);
    }
}

fn switch_tab(i: usize) {
    let next = with(|s, ui| {
        if i == s.active || i >= s.tabs.len() {
            return None;
        }
        stash(s, ui);
        s.active = i;
        let next = unstash(s, ui);
        session_changed(s);
        Some(next)
    });
    if let Some(n) = next {
        after_shown(n);
    }
}

/// Closes a tab (remembered for Ctrl+Shift+T); closing the last one closes the window, as
/// in Explorer. The tab to its right shows next (the one to its left if it was last).
fn close_tab(i: usize) {
    enum After {
        Nothing,
        Quit,
        Show(Shown),
    }
    let after = with(|s, ui| {
        if i >= s.tabs.len() {
            return After::Nothing;
        }
        if s.tabs.len() == 1 {
            if s.other.is_none() {
                return After::Quit;
            }
            // the last tab of a split pane: the pane closes
            if let Some(t) = s.tab_rows.row_data(i) {
                s.closed.push(t.path.to_string());
            }
            let next = panes::close_live(s, ui);
            session_changed(s);
            return After::Show(next);
        }
        if let Some(t) = s.tab_rows.row_data(i) {
            s.closed.push(t.path.to_string());
        }
        let after = if i == s.active {
            stash(s, ui);
            s.tabs.remove(i);
            s.tab_rows.remove(i);
            s.active = i.min(s.tabs.len() - 1);
            After::Show(unstash(s, ui))
        } else {
            s.tabs.remove(i);
            s.tab_rows.remove(i);
            if i < s.active {
                s.active -= 1;
            }
            ui.set_active_tab(s.active as i32);
            probe(s, ui);
            After::Nothing
        };
        session_changed(s);
        after
    });
    match after {
        After::Nothing => {}
        After::Quit => close_window(),
        After::Show(n) => after_shown(n),
    }
}

fn places_model(v: Vec<shell::Place>) -> ModelRc<PlaceData> {
    ModelRc::new(VecModel::from(
        v.into_iter()
            .map(|p| PlaceData { label: p.label.into(), path: p.path.into(), icon: p.icon.map(|i| i.image()).unwrap_or_default(), ..Default::default() })
            .collect::<Vec<_>>(),
    ))
}

/// A character typed into the list starts or extends the filter (not Space on its own,
/// which will be Quick Look's).
fn is_filter_text(text: &str, filter_empty: bool) -> bool {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return false };
    let special = ('\u{F700}'..='\u{F8FF}').contains(&c); // Slint's codes for arrows, F-keys…
    !c.is_control() && !special && !(c == ' ' && filter_empty)
}

/// Burrow Lite draws with the CPU like Burrow, or with its switch on (lite_gpu) with the GPU
/// (OpenGL), the CPU again where that can't start.
fn pick_renderer(settings: &Settings) {
    if !LITE {
        return;
    }
    let gpu = settings.bool("lite_gpu", false) && slint::BackendSelector::new().renderer_name("femtovg".into()).select().is_ok();
    if !gpu {
        let _ = slint::BackendSelector::new().renderer_name("software".into()).select();
    }
}

fn main() {
    crash::watch();
    shell::init_com();
    let settings = Settings::load();
    shelf::load();
    pick_renderer(&settings);
    // another window of this Burrow (Ctrl+N): its folders, and where it goes
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let extra = raw.iter().any(|a| a == instance::NEW_WINDOW_ARG);
    let at = raw.iter().find_map(|a| instance::parse_at(a));
    // a window opened on a saved workspace (Go ▸ its name)
    let workspace = raw.iter().find_map(|a| a.strip_prefix(workspaces::ARG)).and_then(workspaces::get);
    // started with Windows (ready in the background): no window until it's asked for
    let started_hidden = raw.iter().any(|a| a == integration::BACKGROUND_ARG);
    // Win+E (Windows integration) asks for a new tab at the usual place
    let args: Vec<String> = raw
        .into_iter()
        .filter(|a| a != instance::NEW_WINDOW_ARG && a != integration::BACKGROUND_ARG && !a.starts_with(instance::AT_ARG) && !a.starts_with(workspaces::ARG))
        .map(|a| if a == integration::NEW_TAB_ARG { home_or_setting(&settings) } else { folder::normalize(&a) })
        .filter(|a| !a.is_empty())
        .collect();
    // a Burrow is open already: the folders go to it, as tabs (before any window is made)
    let one_window = settings.bool("single_instance", true) && !extra;
    if one_window && instance::hand_off(&args) {
        return;
    }
    let background = !extra && one_window && settings.bool("run_in_background", false);
    let hidden = started_hidden && background;
    let ui = MainWindow::new().expect("can't create the window");
    ui.global::<Theme>().set_icons(shell::icon_font().into());
    let rows = Rc::new(rows::Rows::default());
    ui.set_rows(ModelRc::from(rows.clone()));
    ui.set_lines(ModelRc::new(rows::Lines(rows.clone())));

    // the tabs to open: the folders given on the command line, else last time's tabs (only
    // the showing one is read now; the others when they're first shown)
    let restorable = |p: &str| !p.is_empty() && (!p.starts_with("::") || home::is_home(p));
    let saved_panes = match &workspace {
        Some(w) => panes::saved(Some(&w.layout), restorable),
        None if args.is_empty() && !extra => panes::saved(settings.value("pane_layout"), restorable),
        None => None,
    };
    let (paths, current) = if let Some(sp) = &saved_panes {
        sp.first.clone()
    } else if let Some(w) = &workspace {
        let keep: Vec<(usize, String)> = w.tabs.iter().cloned().enumerate().filter(|(_, p)| restorable(p)).collect();
        let current = keep.iter().position(|(i, _)| *i >= w.cur).unwrap_or(keep.len().saturating_sub(1));
        (keep.into_iter().map(|(_, p)| p).collect(), current)
    } else if !args.is_empty() || extra {
        (args, 0)
    } else {
        let saved = settings.strings("session_tabs");
        let cur = settings.int("session_current", 0).max(0) as usize;
        // places this app can't show yet ("::this-pc"…) are left out
        let keep: Vec<(usize, String)> = saved.into_iter().enumerate().filter(|(_, p)| restorable(p)).collect();
        let current = keep.iter().position(|(i, _)| *i >= cur).unwrap_or(keep.len().saturating_sub(1));
        (keep.into_iter().map(|(_, p)| p).collect(), current)
    };
    let paths = if paths.is_empty() {
        let p = settings.string("new_tab_path");
        vec![if p.is_empty() || p.starts_with("::") { shell::home() } else { p }]
    } else {
        paths
    };
    let tab_rows = Rc::new(VecModel::from(paths.iter().map(|p| tab_data(p)).collect::<Vec<_>>()));
    ui.set_tabs(ModelRc::from(tab_rows.clone()));
    ui.set_command_bar(settings.bool("command_bar", true));
    ui.set_menubar_shown(settings.bool("show_menu_bar", false));
    frame::start(&ui, !settings.bool("windows_title_bar", false));
    ui.set_paste_ok(clipboard::has_files());
    ui.set_active_tab(current as i32);
    let start_mode = grid::Mode::from_name(&settings.string("view_mode"));
    let icon_px = (settings.int("icon_size", 16) as i32).clamp(16, 64);
    ui.set_view_mode(start_mode.index());
    ui.set_icon_size(icon_px as f32);
    shell::set_date_format(&settings.string("date_format"));
    ui.set_sidebar_shown(settings.bool("sidebar_shown", true));
    match at {
        Some([x, y, w, h]) => {
            if w >= 300 && h >= 200 {
                ui.window().set_size(slint::PhysicalSize::new(w as u32, h as u32));
            }
            ui.window().set_position(slint::PhysicalPosition::new(x, y));
        }
        None if !extra => restore_window(&settings, &ui),
        None => {}
    }
    let mut tabs: Vec<Tab> = paths.iter().map(|p| Tab { opening: Some(p.clone()), mode: start_mode, ..Tab::default() }).collect();
    tabs[current] = Tab::default();
    let start = paths[current].clone();
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            ui: ui.as_weak(),
            folder: String::new(),
            entries: vec![],
            view: vec![],
            sel: Selection::default(),
            filter: String::new(),
            rows,
            images: HashMap::new(),
            history: History::default(),
            layout: layout::Layout::from_json(settings.value("view")),
            own_layout: false,
            in_cloud: false,
            fit: HashMap::new(),
            cols: Rc::new(VecModel::default()),
            show_hidden: settings.bool("show_hidden", false),
            space: None,
            message: None,
            generation: 0,
            pending: None,
            watcher: None,
            loading_timer: Timer::default(),
            refresh_timer: Timer::default(),
            message_timer: Timer::default(),
            tabs,
            active: current,
            tab_rows,
            closed: vec![],
            settings,
            save_timer: Timer::default(),
            files: files::Files::default(),
            chrome: chrome::Chrome::default(),
            find: find::Find::default(),
            grid: grid::Grid::new(start_mode, icon_px),
            columns: columns::Columns::default(),
            sidebar: sidebar::Sidebar::default(),
            update: update::Update::default(),
            palette: palette::Palette::default(),
            look: look::Look::default(),
            drives: drives::Drives::default(),
            undos: undo::Undos::default(),
            cut: HashSet::new(),
            places_seen: HashMap::new(),
            extra,
            split: panes::Split::None,
            pane: 0,
            other: None,
            side_target: Default::default(),
            background,
        })
    });

    with(|s, ui| {
        if let Some(sp) = saved_panes {
            panes::restore(s, ui, sp);
        }
        ui.set_tiles(ModelRc::from(s.grid.tiles.clone()));
        ui.set_tile_heads(ModelRc::from(s.grid.heads.clone()));
        ui.set_list_cols(ModelRc::from(s.cols.clone()));
        columns::attach(s, ui);
    });
    thumbs::on_arrival(grid::arrived);

    // the sidebar shows at once; drive names and icons follow (a sleeping disk can take seconds),
    // and the cloud folders (the registry and a look at each folder)
    ui.set_places(places_model(shell::places(false)));
    ui.set_home_place(PlaceData { label: "Home".into(), path: home::HOME.into(), ..Default::default() });
    with(|s, ui| {
        sidebar::set_drives(s, ui, shell::drives(false));
        sidebar::show_bookmarks(s, ui);
        sidebar::show_tags(s, ui);
        shelf::show(s, ui);
        if !s.extra {
            quickaccess::at_start(s); // only if the bookmarks changed since it last ran
        }
        sidebar::show_folded(s, ui);
        update::start(s);
        ui.set_pane_shown(s.settings.bool("preview_pane", true) && !LITE);
        ui.set_preview_layout(columns::layout_index(s));
        rclone::set_path(s.settings.string("rclone_path")); // a copy of rclone that isn't on PATH
        ui.set_theme_choice(palette::theme_index(&s.settings.string("theme")));
        palette::apply_theme(s, ui);
    });
    std::thread::spawn(move || {
        shell::init_com();
        if !LITE {
            integration::repair(); // (Lite never takes over Explorer's entries)
        }
        // ready in the background: Burrow starts with Windows (put back if it went missing;
        // taken away only by turning the switch off, never by a Burrow that just has it off)
        if background && !LITE && !integration::starts_with_windows() {
            let _ = integration::set_start_with_windows(true);
        }
        let (places, drives) = (shell::places(true), shell::drives(true));
        let mut cloud = if LITE { vec![] } else { shell::cloud_folders(true) };
        if !LITE {
            cloud.extend(rclone::places()); // only if rclone is installed
        }
        let net_places = if LITE { vec![] } else { shell::network_places(true) };
        let server = shell::network_icon();
        let home_icon = shell::home_icon();
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                ui.set_home_place(PlaceData {
                    label: "Home".into(),
                    path: home::HOME.into(),
                    icon: home_icon.map(|i| i.image()).unwrap_or_default(),
                    ..Default::default()
                });
                ui.set_places(places_model(places));
                sidebar::paint(s, ui);
                sidebar::set_drives(s, ui, drives);
                sidebar::set_cloud(s, ui, cloud);
                sidebar::set_net_places(s, ui, net_places);
                sidebar::set_server_icon(s, ui, server);
            })
        });
    });

    ui.on_go(|typed| {
        let path = folder::normalize(&folder::expand_vars(&typed, |n| std::env::var(n).ok()));
        if !path.is_empty() {
            with(|_, ui| ui.invoke_focus_list());
            request(path, Keep::default(), true, Undo::None, false);
        }
    });
    ui.on_go_typed(|typed| {
        let path = folder::normalize(&folder::expand_vars(&typed, |n| std::env::var(n).ok()));
        if path.is_empty() {
            return;
        }
        with(|_, ui| ui.invoke_focus_list());
        // spelled as on the disk (looked up on a thread: a slow share)
        std::thread::spawn(move || {
            let path = fileops::true_case(&path);
            let _ = slint::invoke_from_event_loop(move || request(path, Keep::default(), true, Undo::None, false));
        });
    });
    ui.on_back(|| {
        let target = with(|s, _| {
            let cur = s.folder.clone();
            s.history.back(&cur)
        });
        if let Some(t) = target {
            request(t, Keep::default(), false, Undo::Back, false);
        }
    });
    ui.on_forward(|| {
        let target = with(|s, _| {
            let cur = s.folder.clone();
            s.history.forward(&cur)
        });
        if let Some(t) = target {
            request(t, Keep::default(), false, Undo::Forward, false);
        }
    });
    ui.on_up(|| {
        let cur = with(|s, _| s.folder.clone());
        if let Some(p) = home::up_of(&cur) {
            // like Explorer: the folder you came out of is selected
            request(p, Keep::one(&folder::display_name(&cur)), true, Undo::None, false);
        }
    });
    ui.on_refresh(refresh);
    ui.on_toggle_hidden(toggle_hidden);
    ui.on_activate(activate);
    ui.on_sort_by(layout::sort_by);

    // selection
    ui.on_click(|row, ctrl, shift| {
        with(|s, ui| {
            s.sel.click(row as usize, ctrl, shift);
            sync_selection(s, ui);
        })
    });
    ui.on_moved(|row, ctrl, shift| {
        with(|s, ui| {
            s.sel.moved(row as usize, ctrl, shift);
            sync_selection(s, ui);
        })
    });
    ui.on_clear_selection(|| {
        with(|s, ui| {
            s.sel.clear();
            sync_selection(s, ui);
        })
    });
    ui.on_toggle(|row| {
        with(|s, ui| {
            s.sel.toggle(row as usize);
            sync_selection(s, ui);
        })
    });
    ui.on_select_all(|| {
        with(|s, ui| {
            s.sel.all();
            sync_selection(s, ui);
        })
    });
    ui.on_box_start(|ctrl| with(|s, _| s.sel.box_start(ctrl)));
    ui.on_box_rows(|first, last| {
        with(|s, ui| {
            let (first, last) = s.rows.between(first, last); // (lines, headings among them)
            s.sel.box_rows(first, last);
            sync_selection(s, ui);
        })
    });

    // type to filter
    ui.on_typed(|text| {
        with(|s, ui| {
            if !is_filter_text(&text, s.filter.is_empty()) || home::is_virtual(&s.folder) {
                return false;
            }
            let f = format!("{}{}", s.filter, text);
            set_filter(s, ui, f, Keep::default());
            true
        })
    });
    ui.on_filter_back(|| {
        with(|s, ui| {
            let mut f = s.filter.clone();
            f.pop();
            let keep = Keep { current: current_name(s, ui).map(|n| n.to_lowercase()), selected: HashSet::new() };
            set_filter(s, ui, f, keep);
        })
    });
    ui.on_open_find(|| {
        with(|s, ui| {
            ui.set_find_open(true);
            probe(s, ui);
        })
    });
    ui.on_clear_filter(|| {
        with(|s, ui| {
            let keep = keep_now(s, ui);
            set_filter(s, ui, String::new(), keep);
        })
    });

    // tabs
    ui.on_new_tab(|| {
        let p = with(|s, _| new_tab_path(s));
        new_tab(p, true);
    });
    ui.on_close_tab(|i| close_tab(i.max(0) as usize));
    ui.on_reopen_tab(|| {
        if let Some(p) = with(|s, _| s.closed.pop()) {
            new_tab(p, true);
        }
    });
    ui.on_select_tab(|i| switch_tab(i.max(0) as usize));
    ui.on_cycle_tab(|d| {
        let i = with(|s, _| (s.active as i64 + d as i64).rem_euclid(s.tabs.len() as i64) as usize);
        switch_tab(i);
    });
    ui.on_open_in_tab(|p| new_tab(p.to_string(), false));
    // split panes: the other pane's tabs and list
    ui.on_other_tab(|i| {
        panes::activate(Some(i.max(0) as usize), None);
    });
    ui.on_other_close_tab(|i| panes::close_other_tab(i.max(0) as usize));
    ui.on_other_click(|row| {
        let name = with(|s, _| panes::row_name(s, row));
        panes::activate(None, name);
    });
    ui.on_other_open(|row| {
        let name = with(|s, _| panes::row_name(s, row));
        if panes::activate(None, name) {
            let c = with(|_, ui| ui.get_current());
            if c >= 0 {
                activate(c);
            }
        }
    });
    ui.on_other_menu(|row, x, y| {
        let name = with(|s, _| panes::row_name(s, row));
        let some = name.is_some();
        if panes::activate(None, name) {
            let c = with(|_, ui| ui.get_current());
            menu::context_menu(if some { c } else { -1 }, x, y, false);
        }
    });
    ui.on_tab_menu(menu::tab_menu);
    ui.on_bookmark_move(sidebar::move_bookmark);
    ui.on_eject_drive(drives::eject_clicked);
    ui.on_side_menu(menu::side_menu);
    ui.on_usage_resized(|w, h| with(|_, ui| usage::relayout(ui, w, h)));
    ui.on_usage_open(|p| {
        let p = p.to_string();
        if std::fs::metadata(&p).is_ok_and(|m| m.is_dir()) {
            request(p, Keep::default(), true, Undo::None, false);
        } else {
            open_file(&p);
        }
    });
    ui.on_usage_leave(|| {
        let to = with(|s, _| usage::of_place(&s.folder).map(str::to_string));
        if let Some(f) = to {
            request(f, Keep::default(), true, Undo::None, false);
        }
    });
    ui.on_pick_preview_layout(columns::pick_layout);
    ui.on_cancel_cut(files::cancel_cut);
    ui.on_big_toggle(look::toggle);
    ui.on_big_close(look::close);
    ui.on_big_area(look::area);
    ui.on_big_zoomed(look::zoomed);
    ui.on_big_cover(look::covered);
    ui.on_preview_play(look::play);
    ui.on_preview_area(look::pane_area);
    ui.on_preview_toggle(look::pane_toggle);
    ui.on_shelf_click(shelf::clicked);
    ui.on_fold_section(|k| with(|s, ui| {
        sidebar::fold(s, ui, &k);
        probe(s, ui);
    }));
    ui.on_preview_seek(look::pane_seek);
    ui.on_palette_edited(palette::edited);
    ui.on_palette_run(palette::run);
    ui.on_palette_close(palette::close);
    ui.on_sets_edited(setpanel::edited);
    ui.on_sets_step(setpanel::step);
    ui.on_sets_key(setpanel::key);
    ui.on_sets_choices(setpanel::choices_menu);
    ui.on_sets_close(setpanel::close);
    ui.on_open_row_in_tab(|row| {
        let path = with(|s, _| {
            let &i = s.view.get(row.max(0) as usize)?;
            let e = &s.entries[i];
            e.is_dir.then(|| e.path(&s.folder))
        });
        if let Some(p) = path {
            new_tab(p, false);
        }
    });

    // files
    ui.on_clip_files(files::clip);
    ui.on_paste(|| files::paste(files::Engine::Default));
    ui.on_delete(files::delete);
    ui.on_rename_start(files::rename_start);
    ui.on_rename_done(|t| files::rename_done(t.to_string()));
    ui.on_rename_cancelled(files::rename_cancelled);
    ui.on_new_folder(|| files::create(true));
    ui.on_new_file(|| files::create(false));
    ui.on_cancel_task(files::cancel_tasks);
    ui.on_dialog_answer(files::answered);

    // right-click menus, drag and drop
    ui.on_context_menu(menu::context_menu);
    ui.on_menu_chosen(menu::chosen);
    ui.on_menu_closed(menu::closed);
    ui.on_menu_move(menu::step);
    ui.on_menu_open_sub(menu::open_sub);
    ui.on_bar_menu(menu::bar_menu);
    ui.on_bar_hover(chrome::bar_hover);
    ui.on_crumbs_resized(chrome::resized);
    ui.on_address_typed(chrome::typed);
    ui.on_address_focus_changed(chrome::focus_changed);
    ui.on_sub_close(menu::sub_close);
    ui.on_start_drag(menu::start_drag);
    ui.on_view_mode_chosen(|i| grid::set_mode(grid::Mode::from_index(i)));
    ui.on_icon_size_chosen(grid::set_icon_size);
    ui.on_icon_wheel(grid::wheel);
    // (the rows themselves, not the state: these are asked while it's in use)
    let r = with(|s, _| s.rows.clone());
    let (r2, r3) = (r.clone(), r.clone());
    ui.on_line_of(move |i, _| r.line_of(i));
    ui.on_row_at_line(move |i, _| r2.at_line(i));
    ui.on_page_row(move |cur, by| r3.page(cur, by));
    ui.on_tile_at(grid::tile_at);
    ui.on_tile_rect(|i, _| grid::tile_rect(i));
    ui.on_grid_changed(grid::changed);
    ui.on_grid_key(grid::key);
    ui.on_box_rect(grid::box_rect);
    ui.on_col_resize(layout::resize);
    ui.on_col_resize_done(layout::resize_done);
    ui.on_col_drag(layout::drag);
    ui.on_col_drop(layout::dropped);
    ui.on_column_clicked(columns::clicked);
    ui.on_column_drag(columns::drag);
    menu::warm_up();
    // the window exists once the event loop runs
    files::later(menu::accept_drops);
    if one_window {
        instance::listen(arrived);
    }
    files::later(drives::watch);
    files::later(frame::watch);
    crash::test_crash();

    request(start, Keep::default(), false, Undo::None, false);
    ui.window().on_close_requested(|| {
        close_window();
        slint::CloseRequestResponse::HideWindow
    });
    if background {
        tray::start(tray_command);
    }
    if !hidden {
        ui.show().expect("can't show the window");
    } else {
        files::later(trim_memory);
    }
    slint::run_event_loop_until_quit().expect("the window closed with an error");
    tray::stop();
    with(|s, _| {
        s.watcher = None;
        session_changed(s);
        // the other pane's watcher and timer go while the window's thread can still end them
        s.other = None;
        let _ = s.settings.save();
    });
    update::restart_if_asked();
}

#[cfg(test)]
mod tests {
    use super::is_filter_text;

    #[test]
    fn what_typing_filters() {
        assert!(is_filter_text("a", true));
        assert!(is_filter_text("é", true));
        assert!(is_filter_text(" ", false)); // a space inside a filter
        assert!(!is_filter_text(" ", true)); // Space alone is left for Quick Look
        assert!(!is_filter_text("\u{F700}", true)); // an arrow key
        assert!(!is_filter_text("\u{8}", true));
        assert!(!is_filter_text("ab", true));
        assert!(!is_filter_text("", true));
    }
}
