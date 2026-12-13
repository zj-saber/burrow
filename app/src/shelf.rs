//! The shelf: files and folders put aside from anywhere (right-click ▸ Add to shelf), listed in
//! the sidebar, then copied or moved together into the folder that's open (right-click the
//! background ▸ Copy shelf here / Move shelf here), or put on the clipboard for another app.
//! Kept in %APPDATA%\Burrow\shelf.json, so it outlasts a restart. Nothing is read for it but
//! that file, and only when it changes; the section isn't there while the shelf is empty.

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Value};
use slint::{ModelRc, VecModel};

use crate::shell::IconSize;
use crate::{MainWindow, PlaceData, State};

static ITEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn file() -> PathBuf {
    let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home()));
    dir.join("Burrow").join("shelf.json")
}

/// Read once at start.
pub fn load() {
    let list: Vec<String> = std::fs::read_to_string(file())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("items").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect()))
        .unwrap_or_default();
    *ITEMS.lock().unwrap_or_else(|e| e.into_inner()) = list;
}

fn save(list: &[String]) {
    let path = file();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&path, serde_json::to_string_pretty(&json!({ "version": 1, "items": list })).unwrap_or_default());
}

pub fn items() -> Vec<String> {
    ITEMS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn contains(path: &str) -> bool {
    ITEMS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|p| p.eq_ignore_ascii_case(path))
}

/// Puts `paths` on the shelf (each once), or, if all are on it, takes them off.
pub fn toggle(paths: &[String]) -> bool {
    let mut list = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    let added = !paths.iter().all(|p| list.iter().any(|q| q.eq_ignore_ascii_case(p)));
    if added {
        for p in paths {
            if !list.iter().any(|q| q.eq_ignore_ascii_case(p)) {
                list.push(p.clone());
            }
        }
    } else {
        list.retain(|q| !paths.iter().any(|p| p.eq_ignore_ascii_case(q)));
    }
    save(&list);
    added
}

pub fn remove(path: &str) {
    let mut list = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|q| !q.eq_ignore_ascii_case(path));
    save(&list);
}

pub fn clear() {
    let mut list = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    list.clear();
    save(&list);
}

/// Items that are gone (moved or deleted elsewhere) leave the shelf; what's left.
fn prune() -> Vec<String> {
    let mut list = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    let before = list.len();
    list.retain(|p| std::fs::symlink_metadata(p).is_ok());
    if list.len() != before {
        save(&list);
    }
    list.clone()
}

/// The sidebar section: each item with its kind's icon. Whether each is there (and a folder)
/// is asked on a thread, so an item on a sleeping disk or an offline server can't hold the
/// window up.
pub fn show(_s: &mut State, _ui: &MainWindow) {
    std::thread::spawn(|| {
        let found: Vec<(String, bool)> = prune().into_iter().map(|p| {
            let d = std::fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false);
            (p, d)
        }).collect();
        let _ = slint::invoke_from_event_loop(move || {
            crate::with(|s, ui| {
                let rows: Vec<PlaceData> = found
                    .into_iter()
                    .map(|(p, is_dir)| {
                        let name = crate::fileops::file_name(&p).to_string();
                        let ext = if is_dir { String::new() } else { name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default() };
                        PlaceData { label: name.into(), icon: crate::image(s, &ext, is_dir, IconSize::Small), path: p.into(), ..Default::default() }
                    })
                    .collect();
                ui.set_shelf(ModelRc::new(VecModel::from(rows)));
                crate::probe(s, ui);
            })
        });
    });
}

/// A shelf item clicked: a folder opens; a file is shown in its folder, selected.
pub fn clicked(path: slint::SharedString) {
    let path = path.to_string();
    if std::path::Path::new(&path).is_dir() {
        crate::with(|_, ui| ui.invoke_go(path.as_str().into()));
    } else if std::path::Path::new(&path).exists() {
        let parent = crate::fileops::parent_of(&path).to_string();
        crate::go_selecting(parent, crate::fileops::file_name(&path));
    } else {
        crate::with(|s, ui| {
            show(s, ui);
            crate::message(s, ui, "That item isn't there any more".into());
            crate::probe(s, ui);
        });
    }
}

/// Copy or move everything on the shelf into the folder that's open (the shelf empties after
/// a move; after a copy it stays, to copy again elsewhere).
pub fn bring_here(moving: bool) {
    let Some(target) = crate::with(|s, _| (!s.folder.is_empty() && !crate::home::is_virtual(&s.folder)).then(|| s.folder.clone())) else { return };
    // an item already in this folder, or this folder itself, stays where it is
    let list: Vec<String> = prune()
        .into_iter()
        .filter(|p| !crate::fileops::same_path(crate::fileops::parent_of(p), &target) && !crate::fileops::same_path(p, &target))
        .collect();
    if list.is_empty() {
        crate::with(|s, ui| {
            crate::message(s, ui, "Everything on the shelf is in this folder already".into());
            crate::probe(s, ui);
        });
        return;
    }
    if moving {
        let mut all = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|q| !list.iter().any(|p| p.eq_ignore_ascii_case(q)));
        save(&all);
        drop(all);
        crate::with(show);
    }
    crate::files::transfer(list, target, moving, false, crate::files::Engine::Default);
}

/// For the probe.
pub fn probe_lines() -> String {
    format!("shelf={}\n", items().iter().map(|p| crate::fileops::file_name(p)).collect::<Vec<_>>().join("|"))
}
