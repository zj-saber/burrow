//! Burrow, the Rust version (part 8 of core/PROGRESS.md, built up in small parts).
//!
//! The window thread never waits on a disk: folders are read on a background thread and the
//! result comes back as a message; a newer request always wins over an older one still
//! waiting (a sleeping USB disk, an unreachable share). The open folder is watched and read
//! again when it changes.
#![windows_subsystem = "windows"]

mod folder;
mod shell;
mod watch;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use burrow_core::listing::{self, ListError};
use folder::{Column, Entry, History};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

slint::include_modules!();

/// How long a folder may take before the list says "Loading…" (quick folders never flicker).
const LOADING_AFTER: Duration = Duration::from_millis(200);
/// Changes in the open folder are gathered for this long, then it's read once.
const REFRESH_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq)]
enum Undo {
    None,
    Back,
    Forward,
}

struct Pending {
    path: String,
    select: Option<String>,
    record: bool,
    undo: Undo,
    /// re-reading the open folder (F5, a change, hidden files): keeps the scroll position
    refresh: bool,
}

enum Loaded {
    Folder(Vec<Entry>),
    File,
    Missing,
    Error(String),
}

struct State {
    ui: slint::Weak<MainWindow>,
    folder: String,
    entries: Vec<Entry>,
    rows: Rc<VecModel<RowData>>,
    images: HashMap<String, slint::Image>,
    history: History,
    sort_col: Column,
    sort_asc: bool,
    show_hidden: bool,
    generation: u64,
    pending: Option<Pending>,
    watcher: Option<(String, watch::Watcher)>,
    loading_timer: Timer,
    refresh_timer: Timer,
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

/// Reads a folder (on a background thread). Type names and icons for its kinds are looked up
/// here too, so the window thread only copies pixels it already has.
fn load(path: &str, show_hidden: bool, col: Column, asc: bool) -> Loaded {
    match listing::list_dir(path, show_hidden) {
        Ok(items) => {
            let kinds = &shell::KINDS;
            let mut entries: Vec<Entry> = items.into_iter().map(|i| Entry::new(i, |ext, dir| kinds.type_name(ext, dir))).collect();
            let mut seen = std::collections::HashSet::new();
            for e in &entries {
                if seen.insert(shell::icon_key(&e.ext, e.is_dir)) {
                    kinds.icon(&e.ext, e.is_dir);
                }
            }
            folder::sort(&mut entries, col, asc);
            Loaded::Folder(entries)
        }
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

/// Asks for a folder; the answer arrives in `loaded`.
fn request(path: String, select: Option<String>, record: bool, undo: Undo, refresh: bool) {
    let (generation, hidden, col, asc) = with(|s, ui| {
        s.generation += 1;
        let generation = s.generation;
        if !refresh {
            ui.set_address(path.as_str().into());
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
        s.pending = Some(Pending { path: path.clone(), select, record, undo, refresh });
        (generation, s.show_hidden, s.sort_col, s.sort_asc)
    });
    std::thread::spawn(move || {
        shell::init_com();
        let result = load(&path, hidden, col, asc);
        let _ = slint::invoke_from_event_loop(move || loaded(generation, result));
    });
}

fn loaded(generation: u64, result: Loaded) {
    // what to do next, decided inside `with` and done outside it
    enum Next {
        Nothing,
        Request(String),
        Open(String),
    }
    let next = with(|s, ui| {
        if s.generation != generation {
            return Next::Nothing; // a newer request took over
        }
        let Some(p) = s.pending.take() else { return Next::Nothing };
        s.loading_timer.stop();
        ui.set_loading(false);
        match result {
            Loaded::Folder(entries) => {
                if p.record && !s.folder.eq_ignore_ascii_case(&p.path) && !s.folder.is_empty() {
                    let from = s.folder.clone();
                    s.history.visit(&from);
                }
                let keep = p.select.clone();
                s.folder = p.path.clone();
                s.entries = entries;
                ui.set_folder(p.path.as_str().into());
                ui.set_address(p.path.as_str().into());
                ui.set_window_title(format!("{} — Burrow", folder::display_name(&p.path)).into());
                ui.set_can_back(s.history.can_back());
                ui.set_can_forward(s.history.can_forward());
                ui.set_can_up(folder::parent(&p.path).is_some());
                let old_current = ui.get_current();
                show(s, ui, keep.as_deref(), if p.refresh { old_current } else { 0 });
                if !p.refresh {
                    ui.invoke_scroll_top();
                    ui.invoke_show_row(ui.get_current());
                }
                if s.watcher.as_ref().map(|(w, _)| !w.eq_ignore_ascii_case(&p.path)).unwrap_or(true) {
                    s.watcher = None; // stop watching the old folder first
                    let w = watch::Watcher::new(&p.path, || {
                        let _ = slint::invoke_from_event_loop(changed);
                    });
                    s.watcher = Some((p.path.clone(), w));
                }
                probe(s, ui);
                Next::Nothing
            }
            Loaded::File if !p.refresh => {
                ui.set_address(s.folder.as_str().into());
                probe(s, ui);
                Next::Open(p.path)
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
                ui.set_status(format!("Can't open {}: {msg}", p.path).into());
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
        Next::Request(path) => request(path, None, false, Undo::None, true),
        Next::Open(path) => {
            if let Err(e) = shell::open(&path) {
                with(|_, ui| ui.set_status(format!("Can't open {path}: {e}").into()));
            }
        }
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
    ui.set_address(s.folder.as_str().into());
    ui.set_status(msg.into());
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
    let busy = with(|s, _| s.pending.as_ref().is_some_and(|p| !p.refresh));
    if busy {
        return; // a folder is being opened: it will be read fresh anyway
    }
    let (path, keep) = with(|s, ui| (s.folder.clone(), current_name(s, ui)));
    if !path.is_empty() {
        request(path, keep, false, Undo::None, true);
    }
}

fn image(s: &mut State, ext: &str, is_dir: bool) -> slint::Image {
    let key = shell::icon_key(ext, is_dir);
    if let Some(i) = s.images.get(&key) {
        return i.clone();
    }
    let img = shell::KINDS.icon(ext, is_dir).map(|r| r.image()).unwrap_or_default();
    s.images.insert(key, img.clone());
    img
}

/// Puts the entries (already sorted) into the list and selects `select` (by name), else the
/// row at `fallback` (or the last one).
fn show(s: &mut State, ui: &MainWindow, select: Option<&str>, fallback: i32) {
    let entries = std::mem::take(&mut s.entries);
    let rows: Vec<RowData> = entries
        .iter()
        .map(|e| RowData {
            name: e.name.as_str().into(),
            size: if e.is_dir { SharedString::new() } else { folder::human_size(e.size).into() },
            kind: e.type_name.as_str().into(),
            modified: shell::local_time(e.mtime).into(),
            icon: image(s, &e.ext, e.is_dir),
            is_dir: e.is_dir,
        })
        .collect();
    s.entries = entries;
    let n = rows.len() as i32;
    s.rows.set_vec(rows);
    let current = select
        .and_then(|name| s.entries.iter().position(|e| e.name.eq_ignore_ascii_case(name)))
        .map(|i| i as i32)
        .unwrap_or(fallback.min(n - 1).max(0));
    ui.set_current(if n == 0 { -1 } else { current });
    ui.set_sort_col(s.sort_col.index());
    ui.set_sort_asc(s.sort_asc);
    let (dirs, files) = s.entries.iter().fold((0, 0), |(d, f), e| if e.is_dir { (d + 1, f) } else { (d, f + 1) });
    let mut status = match n {
        0 => String::new(),
        _ => format!("{n} item{}  ·  {dirs} folder{}, {files} file{}", plural(n as usize), plural(dirs), plural(files)),
    };
    if s.show_hidden {
        status.push_str(if status.is_empty() { "Hidden files shown" } else { "  ·  hidden files shown" });
    }
    ui.set_status(status.into());
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn current_name(s: &State, ui: &MainWindow) -> Option<String> {
    let i = ui.get_current();
    if i < 0 {
        return None;
    }
    s.entries.get(i as usize).map(|e| e.name.clone())
}

/// For tests (BURROW_PROBE=<file>): what the window shows, written after every change.
fn probe(s: &State, ui: &MainWindow) {
    let Ok(file) = std::env::var("BURROW_PROBE") else { return };
    let names: Vec<String> = s.rows.iter().map(|r| r.name.to_string()).collect();
    let text = format!(
        "folder={}\nitems={}\ncurrent={}\nhidden={}\nloading={}\nstatus={}\nnames={}\nend=1\n",
        s.folder,
        names.len(),
        current_name(s, ui).unwrap_or_default(),
        s.show_hidden as u8,
        ui.get_loading() as u8,
        ui.get_status(),
        names.join("|"),
    );
    // written in place (a rename fails while a test has the file open); the last line tells
    // a reader it got all of it
    let _ = std::fs::write(&file, text);
}

fn places_model(v: Vec<shell::Place>) -> ModelRc<PlaceData> {
    ModelRc::new(VecModel::from(
        v.into_iter()
            .map(|p| PlaceData { label: p.label.into(), path: p.path.into(), icon: p.icon.map(|i| i.image()).unwrap_or_default() })
            .collect::<Vec<_>>(),
    ))
}

fn main() {
    shell::init_com();
    let ui = MainWindow::new().expect("can't create the window");
    let rows = Rc::new(VecModel::<RowData>::default());
    ui.set_rows(ModelRc::from(rows.clone()));
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            ui: ui.as_weak(),
            folder: String::new(),
            entries: vec![],
            rows,
            images: HashMap::new(),
            history: History::default(),
            sort_col: Column::Name,
            sort_asc: true,
            show_hidden: false,
            generation: 0,
            pending: None,
            watcher: None,
            loading_timer: Timer::default(),
            refresh_timer: Timer::default(),
        })
    });

    // the sidebar shows at once; drive names and icons follow (a sleeping disk can take seconds)
    ui.set_places(places_model(shell::places(false)));
    ui.set_drives(places_model(shell::drives(false)));
    std::thread::spawn(|| {
        shell::init_com();
        let (places, drives) = (shell::places(true), shell::drives(true));
        let _ = slint::invoke_from_event_loop(move || {
            with(|_, ui| {
                ui.set_places(places_model(places));
                ui.set_drives(places_model(drives));
            })
        });
    });

    ui.on_go(|typed| {
        let path = folder::normalize(&folder::expand_vars(&typed, |n| std::env::var(n).ok()));
        if !path.is_empty() {
            with(|_, ui| ui.invoke_focus_list());
            request(path, None, true, Undo::None, false);
        }
    });
    ui.on_back(|| {
        let target = with(|s, _| {
            let cur = s.folder.clone();
            s.history.back(&cur)
        });
        if let Some(t) = target {
            request(t, None, false, Undo::Back, false);
        }
    });
    ui.on_forward(|| {
        let target = with(|s, _| {
            let cur = s.folder.clone();
            s.history.forward(&cur)
        });
        if let Some(t) = target {
            request(t, None, false, Undo::Forward, false);
        }
    });
    ui.on_up(|| {
        let cur = with(|s, _| s.folder.clone());
        if let Some(p) = folder::parent(&cur) {
            // like Explorer: the folder you came out of is selected
            request(p, Some(folder::display_name(&cur)), true, Undo::None, false);
        }
    });
    ui.on_refresh(refresh);
    ui.on_toggle_hidden(|| {
        with(|s, _| s.show_hidden = !s.show_hidden);
        refresh();
    });
    ui.on_activate(|i| {
        let target = with(|s, _| s.entries.get(i as usize).map(|e| (burrow_core::walk::join(&s.folder, &e.name), e.is_dir)));
        match target {
            Some((path, true)) => request(path, None, true, Undo::None, false),
            Some((path, false)) => {
                if let Err(e) = shell::open(&path) {
                    with(|_, ui| ui.set_status(format!("Can't open {path}: {e}").into()));
                }
            }
            None => {}
        }
    });
    ui.on_sort_by(|i| {
        with(|s, ui| {
            let keep = current_name(s, ui);
            let col = Column::from_index(i);
            if s.sort_col == col {
                s.sort_asc = !s.sort_asc;
            } else {
                s.sort_col = col;
                s.sort_asc = true;
            }
            let (c, a) = (s.sort_col, s.sort_asc);
            folder::sort(&mut s.entries, c, a);
            show(s, ui, keep.as_deref(), 0);
            ui.invoke_show_row(ui.get_current());
            probe(s, ui);
        })
    });

    let start = std::env::args().nth(1).map(|a| folder::normalize(&a)).unwrap_or_else(shell::home);
    request(start, None, false, Undo::None, false);
    ui.run().expect("the window closed with an error");
    with(|s, _| s.watcher = None);
}
