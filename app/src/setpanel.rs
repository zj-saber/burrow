//! Settings as a drop-down (the gear, ☰ ▸ Tools ▸ Settings…, Ctrl+,): every setting on one
//! line, a search box on top, over the window's top right. It stays open while you work, and
//! a change works at once (palette.rs does the work, as the palette's would).
//!
//! Keys: ↑ ↓ move, ← → change a choice, Enter (or Space when nothing's typed) flips a switch or
//! moves a choice on, Esc or Ctrl+, closes. A click moves a choice on; a right-click lists them.

use slint::{Model, ModelRc, SharedString, VecModel};

use crate::{with, MainWindow, SettingRow, State};

/// The rows the search keeps: a row whose name or any of whose choices has every word typed,
/// under its heading (a heading with nothing left under it goes).
fn matching(all: Vec<SettingRow>, query: &str) -> Vec<SettingRow> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    if words.is_empty() {
        return all;
    }
    let mut out: Vec<SettingRow> = vec![];
    let mut heading: Option<SettingRow> = None;
    for r in all {
        if r.kind == 0 {
            heading = Some(r);
            continue;
        }
        let mut text = r.label.to_lowercase();
        for o in r.options.iter() {
            text.push(' ');
            text.push_str(&o.to_lowercase());
        }
        if words.iter().all(|w| text.contains(w.as_str())) {
            if let Some(h) = heading.take() {
                out.push(h);
            }
            out.push(r);
        }
    }
    out
}

/// The next row that isn't a heading, from `from` going `dir` (or None).
fn selectable(rows: &[SettingRow], from: i32, dir: i32) -> Option<i32> {
    let mut i = from;
    while i >= 0 && (i as usize) < rows.len() {
        if rows[i as usize].kind != 0 {
            return Some(i);
        }
        i += dir;
    }
    None
}

fn rows_now(ui: &MainWindow) -> Vec<SettingRow> {
    ui.get_sets_rows().iter().collect()
}

/// The rows again, as the settings are now (after a change, or a new search).
fn refresh(s: &State, ui: &MainWindow, fresh_search: bool) {
    let rows = matching(crate::palette::settings_rows(s), &ui.get_sets_text());
    let cur = if fresh_search {
        selectable(&rows, 0, 1).unwrap_or(-1)
    } else {
        let c = ui.get_sets_current().min(rows.len() as i32 - 1);
        selectable(&rows, c, -1).or_else(|| selectable(&rows, c, 1)).unwrap_or(-1)
    };
    ui.set_sets_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_sets_current(cur);
}

pub fn toggle() {
    if with(|_, ui| ui.get_sets_open()) {
        close();
    } else {
        open();
    }
}

pub fn open() {
    with(|s, ui| {
        ui.set_sets_text(SharedString::new());
        refresh(s, ui, true);
        ui.set_sets_open(true);
        ui.invoke_focus_sets();
        crate::probe(s, ui);
    })
}

pub fn close() {
    with(|s, ui| {
        if !ui.get_sets_open() {
            return;
        }
        ui.set_sets_open(false);
        ui.invoke_focus_list();
        crate::probe(s, ui);
    })
}

pub fn edited(_text: SharedString) {
    with(|s, ui| {
        refresh(s, ui, true);
        crate::probe(s, ui);
    })
}

/// Row `i` changed by `delta`: a choice to the next (or previous) one, round and round; a
/// switch flipped.
pub fn step(i: i32, delta: i32) {
    let Some(r) = with(|_, ui| {
        ui.set_sets_current(i);
        rows_now(ui).into_iter().nth(usize::try_from(i).ok()?)
    }) else {
        return;
    };
    match r.kind {
        1 => {
            let n = r.options.row_count() as i32;
            if n > 1 {
                crate::palette::settings_choose(&r.id, (r.index + delta).rem_euclid(n));
            }
        }
        2 => crate::palette::settings_switch(&r.id, !r.on),
        _ => {}
    }
    changed();
}

/// A setting was changed (here, or by the palette): the rows show it.
pub fn changed() {
    with(|s, ui| {
        if ui.get_sets_open() {
            refresh(s, ui, false);
            crate::probe(s, ui);
        }
    })
}

/// A key in the drop-down: up, down, left, right, enter, space. Whether it was used.
pub fn key(k: SharedString) -> bool {
    let (rows, cur, typed) = with(|_, ui| (rows_now(ui), ui.get_sets_current(), !ui.get_sets_text().is_empty()));
    match k.as_str() {
        "up" | "down" => {
            let dir = if k == "up" { -1 } else { 1 };
            if let Some(n) = selectable(&rows, cur + dir, dir) {
                with(|s, ui| {
                    ui.set_sets_current(n);
                    crate::probe(s, ui);
                });
            }
            true
        }
        "left" | "right" if cur >= 0 && rows.get(cur as usize).is_some_and(|r| r.kind == 1) => {
            step(cur, if k == "left" { -1 } else { 1 });
            true
        }
        "enter" if cur >= 0 => {
            step(cur, 1);
            true
        }
        "space" if cur >= 0 && !typed => {
            step(cur, 1);
            true
        }
        _ => false,
    }
}

/// A right-click on a choice: its choices, as a menu at window point (x, y).
pub fn choices_menu(i: i32, x: f32, y: f32) {
    with(|s, ui| {
        let Some(r) = rows_now(ui).into_iter().nth(i.max(0) as usize).filter(|r| r.kind == 1) else { return };
        ui.set_sets_current(i);
        let items = r
            .options
            .iter()
            .enumerate()
            .map(|(k, o)| crate::MenuItem { checked: k as i32 == r.index, ..crate::menu::item(&format!("setopt:{}:{k}", r.id), &o, "") })
            .collect();
        crate::menu::show_menu(s, ui, items, x, y, false);
    });
    crate::files::later(|| with(|_, ui| ui.invoke_show_menu()));
}

/// One of those choices was picked (menu id "setopt:<setting>:<index>").
pub fn pick_choice(id: &str) {
    let mut parts = id.splitn(3, ':').skip(1);
    let (Some(key), Some(k)) = (parts.next(), parts.next().and_then(|k| k.parse::<i32>().ok())) else { return };
    crate::palette::settings_choose(key, k);
    changed();
}

/// For the probe: open or not, each row as id=index or id=on, and the current row's id.
pub fn probe_lines(ui: &MainWindow) -> String {
    let open = ui.get_sets_open();
    let rows = if open { rows_now(ui) } else { vec![] };
    let line: Vec<String> = rows
        .iter()
        .filter(|r| r.kind != 0)
        .map(|r| format!("{}={}", r.id, if r.kind == 1 { r.index.to_string() } else { (r.on as u8).to_string() }))
        .collect();
    let cur = usize::try_from(ui.get_sets_current()).ok().and_then(|c| rows.get(c)).map(|r| r.id.to_string()).unwrap_or_default();
    format!("settings_open={}\nsettings_rows={}\nsettings_current={cur}\n", open as u8, line.join("|"))
}
