//! Burrow, the Rust version (part 8 of core/PROGRESS.md, built up in small parts).
#![windows_subsystem = "windows"]

mod folder;
mod shell;

use std::cell::RefCell;
use std::rc::Rc;

use burrow_core::listing::{self, ListError};
use folder::{Column, Entry, History};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

slint::include_modules!();

struct State {
    folder: String,
    entries: Vec<Entry>,
    history: History,
    sort_col: Column,
    sort_asc: bool,
    show_hidden: bool,
    shell: shell::Shell,
}

type Shared = Rc<RefCell<State>>;

fn read(state: &Shared, path: &str) -> Result<Vec<Entry>, String> {
    let show_hidden = state.borrow().show_hidden;
    let items = listing::list_dir(path, show_hidden).map_err(|e| match e {
        ListError::Os(code) => shell::os_message(code),
        ListError::BadName => "A name in this folder can't be read".to_string(),
    })?;
    let mut s = state.borrow_mut();
    let shell = &mut s.shell;
    Ok(items.into_iter().map(|i| Entry::new(i, |ext, dir| shell.type_name(ext, dir))).collect())
}

/// Puts the entries (already sorted) into the list and selects `select` (by name), else the first.
fn show(ui: &MainWindow, state: &Shared, select: Option<&str>) {
    let mut s = state.borrow_mut();
    let s = &mut *s;
    let rows: Vec<RowData> = s
        .entries
        .iter()
        .map(|e| RowData {
            name: e.name.as_str().into(),
            size: if e.is_dir { SharedString::new() } else { folder::human_size(e.size).into() },
            kind: e.type_name.as_str().into(),
            modified: shell::local_time(e.mtime).into(),
            icon: s.shell.icon(&e.ext, e.is_dir),
            is_dir: e.is_dir,
        })
        .collect();
    let n = rows.len();
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    let current = select
        .and_then(|name| s.entries.iter().position(|e| e.name.eq_ignore_ascii_case(name)))
        .unwrap_or(0);
    ui.set_current(if n == 0 { -1 } else { current as i32 });
    ui.set_sort_col(s.sort_col.index());
    ui.set_sort_asc(s.sort_asc);
    let (dirs, files) = s.entries.iter().fold((0, 0), |(d, f), e| if e.is_dir { (d + 1, f) } else { (d, f + 1) });
    ui.set_status(SharedString::from(match (dirs, files) {
        (0, 0) => String::new(),
        _ => format!("{n} item{}  ·  {dirs} folder{}, {files} file{}", plural(n), plural(dirs), plural(files)),
    }));
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Opens a folder. `record` adds the folder being left to the back history.
fn open_folder(ui: &MainWindow, state: &Shared, path: &str, select: Option<&str>, record: bool) -> bool {
    let mut entries = match read(state, path) {
        Ok(e) => e,
        Err(msg) => {
            ui.set_status(format!("Can't open {path}: {msg}").into());
            ui.set_address(state.borrow().folder.as_str().into());
            return false;
        }
    };
    {
        let mut s = state.borrow_mut();
        folder::sort(&mut entries, s.sort_col, s.sort_asc);
        if record && !s.folder.eq_ignore_ascii_case(path) {
            let from = s.folder.clone();
            s.history.visit(&from);
        }
        s.folder = path.to_string();
        s.entries = entries;
        ui.set_folder(path.into());
        ui.set_address(path.into());
        ui.set_window_title(format!("{} — Burrow", folder::display_name(path)).into());
        ui.set_can_back(s.history.can_back());
        ui.set_can_forward(s.history.can_forward());
        ui.set_can_up(folder::parent(path).is_some());
    }
    ui.invoke_scroll_top();
    show(ui, state, select);
    ui.invoke_show_row(ui.get_current());
    true
}

fn current_name(ui: &MainWindow, state: &Shared) -> Option<String> {
    let i = ui.get_current();
    state.borrow().entries.get(i.max(0) as usize).filter(|_| i >= 0).map(|e| e.name.clone())
}

fn main() {
    shell::init_com();
    let ui = MainWindow::new().expect("can't create the window");
    let state: Shared = Rc::new(RefCell::new(State {
        folder: String::new(),
        entries: vec![],
        history: History::default(),
        sort_col: Column::Name,
        sort_asc: true,
        show_hidden: false,
        shell: shell::Shell::default(),
    }));

    let to_model = |v: Vec<shell::Place>| {
        ModelRc::new(VecModel::from(
            v.into_iter().map(|p| PlaceData { label: p.label.into(), path: p.path.into(), icon: p.icon }).collect::<Vec<_>>(),
        ))
    };
    ui.set_places(to_model(shell::places()));
    ui.set_drives(to_model(shell::drives()));

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_go(move |typed| {
        let ui = weak.unwrap();
        let path = folder::normalize(&folder::expand_vars(&typed, |n| std::env::var(n).ok()));
        if path.is_empty() {
            return;
        }
        let p = std::path::Path::new(&path);
        if p.is_dir() {
            if open_folder(&ui, &st, &path, None, true) {
                ui.invoke_focus_list();
            }
        } else if p.is_file() {
            ui.set_address(st.borrow().folder.as_str().into());
            if let Err(e) = shell::open(&path) {
                ui.set_status(format!("Can't open {path}: {e}").into());
            }
        } else {
            ui.set_status(format!("Can't find {path}").into());
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_back(move || {
        let ui = weak.unwrap();
        let cur = st.borrow().folder.clone();
        let target = st.borrow_mut().history.back(&cur);
        if let Some(t) = target {
            if !open_folder(&ui, &st, &t, None, false) {
                st.borrow_mut().history.forward(&t); // put it back the way it was
            }
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_forward(move || {
        let ui = weak.unwrap();
        let cur = st.borrow().folder.clone();
        let target = st.borrow_mut().history.forward(&cur);
        if let Some(t) = target {
            if !open_folder(&ui, &st, &t, None, false) {
                st.borrow_mut().history.back(&t);
            }
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_up(move || {
        let ui = weak.unwrap();
        let cur = st.borrow().folder.clone();
        if let Some(p) = folder::parent(&cur) {
            // like Explorer: the folder you came out of is selected
            open_folder(&ui, &st, &p, Some(&folder::display_name(&cur)), true);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_refresh(move || {
        let ui = weak.unwrap();
        let cur = st.borrow().folder.clone();
        let keep = current_name(&ui, &st);
        open_folder(&ui, &st, &cur, keep.as_deref(), false);
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_activate(move |i| {
        let ui = weak.unwrap();
        let (path, is_dir) = {
            let s = st.borrow();
            match s.entries.get(i as usize) {
                Some(e) => (burrow_core::walk::join(&s.folder, &e.name), e.is_dir),
                None => return,
            }
        };
        if is_dir {
            open_folder(&ui, &st, &path, None, true);
        } else if let Err(e) = shell::open(&path) {
            ui.set_status(format!("Can't open {path}: {e}").into());
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_sort_by(move |i| {
        let ui = weak.unwrap();
        let keep = current_name(&ui, &st);
        {
            let mut s = st.borrow_mut();
            let col = Column::from_index(i);
            if s.sort_col == col {
                s.sort_asc = !s.sort_asc;
            } else {
                s.sort_col = col;
                s.sort_asc = true;
            }
            let (c, a) = (s.sort_col, s.sort_asc);
            folder::sort(&mut s.entries, c, a);
        }
        show(&ui, &st, keep.as_deref());
        ui.invoke_show_row(ui.get_current());
    });

    let start = std::env::args().nth(1).map(|a| folder::normalize(&a)).filter(|p| std::path::Path::new(p).is_dir());
    let home = shell::home();
    if !open_folder(&ui, &state, start.as_deref().unwrap_or(&home), None, false) {
        open_folder(&ui, &state, &home, None, false);
    }
    ui.run().expect("the window closed with an error");
}
