//! The Settings window (☰ ▸ Settings…, Ctrl+,): the settings the palette finds by name, laid
//! out in one place as the Python app's Settings are. A change works at once, as the palette's
//! does (palette.rs does the work), and the window shows what's set after it.

use std::cell::RefCell;

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{with, SettingsWindow};

thread_local! {
    static WIN: RefCell<Option<SettingsWindow>> = const { RefCell::new(None) };
}

pub fn open() {
    if let Some(w) = WIN.with_borrow(|w| w.clone_strong_opt()) {
        let _ = w.show();
        w.window().request_redraw();
        return;
    }
    let Ok(win) = SettingsWindow::new() else { return };
    win.on_chose(|i, index| {
        let Some(id) = row_id(i) else { return };
        crate::palette::settings_choose(&id, index);
        refresh();
    });
    win.on_switched(|i, on| {
        let Some(id) = row_id(i) else { return };
        crate::palette::settings_switch(&id, on);
        refresh();
    });
    win.on_cancel(close);
    WIN.with_borrow_mut(|w| *w = Some(win.clone_strong()));
    refresh();
    super::show(&win, drop_it);
    with(|s, ui| crate::probe(s, ui));
}

trait CloneOpt {
    fn clone_strong_opt(&self) -> Option<SettingsWindow>;
}

impl CloneOpt for Option<SettingsWindow> {
    fn clone_strong_opt(&self) -> Option<SettingsWindow> {
        self.as_ref().map(|w| w.clone_strong())
    }
}

fn row_id(i: i32) -> Option<String> {
    use slint::Model;
    WIN.with_borrow(|w| w.as_ref().and_then(|w| w.get_rows().row_data(i as usize)).map(|r| r.id.to_string()))
}

/// The rows again, as the settings are now (and the window's light or dark).
fn refresh() {
    let (rows, theme) = with(|s, ui| (crate::palette::settings_rows(s), super::theme(ui)));
    WIN.with_borrow(|w| {
        if let Some(w) = w {
            w.set_theme_choice(theme);
            w.set_rows(ModelRc::new(VecModel::from(rows)));
        }
    });
}

fn drop_it() {
    WIN.with_borrow_mut(|w| *w = None);
    with(|s, ui| crate::probe(s, ui));
}

pub fn close() {
    let w = WIN.with_borrow_mut(|w| w.take());
    if let Some(w) = w {
        let _ = w.hide();
    }
    with(|s, ui| crate::probe(s, ui));
}

/// For the probe: open or not, and each row as id=index or id=on.
pub fn probe_lines() -> String {
    use slint::Model;
    let rows = WIN.with_borrow(|w| {
        w.as_ref().map(|w| {
            w.get_rows()
                .iter()
                .filter(|r| r.kind != 0)
                .map(|r| format!("{}={}", r.id, if r.kind == 1 { r.index.to_string() } else { (r.on as u8).to_string() }))
                .collect::<Vec<_>>()
                .join("|")
        })
    });
    format!("settings_open={}\nsettings_rows={}\n", rows.is_some() as u8, rows.unwrap_or_default())
}
