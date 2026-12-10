//! The command palette (Ctrl+Shift+P, View ▸ Command palette): every entry of the menus and a
//! few settings, found by typing part of their names. The entries come from the menus
//! themselves (`chrome::items`) and run the way a menu runs them, so whatever a menu gains, the
//! palette has too.

use std::collections::HashSet;

use slint::{ModelRc, VecModel};

use crate::{chrome, with, MainWindow, MenuItem, State};

/// The menus it gathers, and the name each entry is shown under.
const MENUS: [(&str, &str); 7] = [("file", "File"), ("edit", "Edit"), ("view_menu", "View"), ("sort", "Sort"), ("header", "Columns"), ("go", "Go"), ("tools", "Tools")];

/// Settings with no menu entry of their own: (key, name, default).
pub const SETTINGS: [(&str, &str, bool); 10] = [
    ("confirm_delete", "Ask before deleting to the Recycle Bin", true),
    ("confirm_delete_permanent", "Ask before deleting permanently", true),
    ("use_teracopy", "Copy and move with TeraCopy (when it's installed)", true),
    ("teracopy_close", "TeraCopy closes when it's done", false),
    ("everything_sizes", "Folder sizes from Everything", true),
    ("sidebar_cloud", "Sidebar shows Cloud", true),
    ("sidebar_network", "Sidebar shows Network", true),
    ("check_updates", "Check for updates at start", true),
    ("single_instance", "One window (later starts open tabs in it)", true),
    ("run_in_background", "Ready in the background (tray icon, starts with Windows, closing hides)", false),
];

/// Settings with a few choices: (key, name, the values, and how each is shown).
const THEMES: [(&str, &str); 3] = [("system", "as Windows"), ("light", "light"), ("dark", "dark")];
/// The Python app's date formats (strftime), shown as today's date in each.
const DATE_FORMATS: [&str; 5] = ["%Y-%m-%d %H:%M", "%d/%m/%Y %H:%M", "%m/%d/%Y %I:%M %p", "%d %b %Y %H:%M", "%Y-%m-%d %H:%M:%S"];

/// The theme setting as the window's number (0 as Windows, 1 light, 2 dark).
pub fn theme_index(value: &str) -> i32 {
    THEMES.iter().position(|t| t.0 == value).unwrap_or(0) as i32
}

fn setting(id: String, text: String, checked: bool) -> MenuItem {
    MenuItem { id: id.into(), text: text.into(), keys: Default::default(), enabled: true, checked, separator: false, submenu: false, swatch: Default::default() }
}

#[derive(Default)]
pub struct Palette {
    all: Vec<MenuItem>,
    shown: Vec<MenuItem>,
}

fn entries(s: &State, ui: &MainWindow) -> Vec<MenuItem> {
    let mut seen = HashSet::new();
    let mut v = vec![];
    for (kind, title) in MENUS {
        for m in chrome::items(s, ui, kind) {
            if m.separator || m.submenu || m.id == "palette" || !seen.insert(m.id.to_string()) {
                continue;
            }
            v.push(MenuItem { text: format!("{title}: {}", m.text).into(), ..m });
        }
    }
    let theme = theme_index(&s.settings.string("theme"));
    for (i, (_, name)) in THEMES.iter().enumerate() {
        v.push(setting(format!("pick:theme:{i}"), format!("Settings: Theme {name}"), theme == i as i32));
    }
    let date = s.settings.string("date_format");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or_default();
    for (i, f) in DATE_FORMATS.iter().enumerate() {
        let example = crate::shell::local_time_as(now, f);
        v.push(setting(format!("pick:date_format:{i}"), format!("Settings: Dates like {example}"), date == *f || (date.is_empty() && i == 0)));
    }
    let new_tab = s.settings.string("new_tab_path");
    let home = new_tab.is_empty() || new_tab.starts_with("::");
    v.push(setting("newtab:home".into(), "Settings: New tabs open Home".into(), home));
    if !s.folder.is_empty() {
        let here = crate::folder::display_name(&s.folder);
        v.push(setting("newtab:here".into(), format!("Settings: New tabs open {here} (this folder)"), !home && new_tab.eq_ignore_ascii_case(&s.folder)));
    }
    for (key, name, default) in SETTINGS {
        v.push(setting(format!("set:{key}"), format!("Settings: {name}"), s.settings.bool(key, default)));
    }
    v
}

/// A choice from the palette: theme, date format, where new tabs open.
pub fn pick(id: &str) {
    with(|s, ui| {
        let text = match id.split(':').collect::<Vec<_>>().as_slice() {
            ["pick", "theme", i] => {
                let Some(&(value, name)) = i.parse::<usize>().ok().and_then(|i| THEMES.get(i)) else { return };
                s.settings.set("theme", value);
                ui.set_theme_choice(theme_index(value));
                format!("Theme {name}")
            }
            ["pick", "date_format", i] => {
                let Some(&f) = i.parse::<usize>().ok().and_then(|i| DATE_FORMATS.get(i)) else { return };
                s.settings.set("date_format", f);
                crate::shell::set_date_format(f);
                crate::redraw_rows(s, ui);
                "Dates changed".to_string()
            }
            ["newtab", "home"] => {
                s.settings.set("new_tab_path", "");
                "New tabs open Home".to_string()
            }
            ["newtab", "here"] => {
                let f = s.folder.clone();
                s.settings.set("new_tab_path", f.as_str());
                format!("New tabs open {}", crate::folder::display_name(&f))
            }
            _ => return,
        };
        crate::save_soon(s);
        crate::message(s, ui, text);
        crate::probe(s, ui);
    })
}

/// Every word typed is somewhere in the entry's name (any case).
fn matches(text: &str, query: &str) -> bool {
    let t = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| t.contains(w))
}

/// The entries matching `query`: those whose name (after "View: ") starts with it first.
pub fn filter(all: &[MenuItem], query: &str) -> Vec<MenuItem> {
    let q = query.trim().to_lowercase();
    let mut v: Vec<&MenuItem> = all.iter().filter(|m| matches(&m.text, &q)).collect();
    v.sort_by_key(|m| {
        let t = m.text.as_str();
        let name = t.split_once(": ").map(|(_, n)| n).unwrap_or(t).to_lowercase();
        !(q.is_empty() || name.starts_with(&q))
    });
    v.into_iter().cloned().collect()
}

fn show(s: &mut State, ui: &MainWindow, query: &str) {
    s.palette.shown = filter(&s.palette.all, query);
    ui.set_palette_items(ModelRc::new(VecModel::from(s.palette.shown.clone())));
    ui.set_palette_current(0);
}

pub fn open() {
    with(|s, ui| {
        s.palette.all = entries(s, ui);
        ui.set_palette_text(Default::default());
        show(s, ui, "");
        ui.set_palette_open(true);
        ui.invoke_focus_palette();
        crate::probe(s, ui);
    })
}

pub fn edited(text: slint::SharedString) {
    with(|s, ui| {
        show(s, ui, &text);
        crate::probe(s, ui);
    })
}

/// Enter or a click: the entry runs as its menu entry would (a greyed one doesn't).
pub fn run(index: i32) {
    let id = with(|s, ui| {
        let m = s.palette.shown.get(usize::try_from(index).ok()?)?.clone();
        if !m.enabled {
            return None;
        }
        close_in(s, ui);
        Some(m.id)
    });
    if let Some(id) = id {
        crate::menu::chosen(id);
    }
}

pub fn close() {
    with(close_in)
}

fn close_in(s: &mut State, ui: &MainWindow) {
    ui.set_palette_open(false);
    ui.invoke_focus_list();
    crate::probe(s, ui);
}

/// A setting from the palette, turned on or off.
pub fn toggle_setting(key: &str) {
    with(|s, ui| {
        let Some(&(_, name, default)) = SETTINGS.iter().find(|x| x.0 == key) else { return };
        let on = !s.settings.bool(key, default);
        s.settings.set(key, on);
        crate::save_soon(s);
        match key {
            "sidebar_cloud" => crate::sidebar::show_cloud(s, ui),
            "sidebar_network" => crate::sidebar::show_network(s, ui),
            "run_in_background" => crate::background_changed(s, on),
            _ => {}
        }
        let later = if matches!(key, "single_instance" | "check_updates") { " (from the next start)" } else { "" };
        crate::message(s, ui, format!("{name}: {}{later}", if on { "on" } else { "off" }));
        crate::probe(s, ui);
    })
}

/// For the probe: open or not, and the entries shown (ids).
pub fn probe_lines(s: &State, ui: &MainWindow) -> String {
    let ids: Vec<&str> = s.palette.shown.iter().map(|m| m.id.as_str()).collect();
    format!("palette={}\npalette_items={}\n", ui.get_palette_open() as u8, if ui.get_palette_open() { ids.join("|") } else { String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, text: &str) -> MenuItem {
        MenuItem { id: id.into(), text: text.into(), keys: Default::default(), enabled: true, checked: false, separator: false, submenu: false, swatch: Default::default() }
    }

    #[test]
    fn finds_by_any_words_names_first() {
        let all = vec![entry("hidden", "View: Show hidden files"), entry("preview_pane", "View: Preview pane"), entry("new_tab", "File: New tab"), entry("explorer", "Tools: Show in Explorer")];
        let ids = |q: &str| filter(&all, q).into_iter().map(|m| m.id.to_string()).collect::<Vec<_>>();
        assert_eq!(ids(""), ["hidden", "preview_pane", "new_tab", "explorer"]);
        assert_eq!(ids("show"), ["hidden", "explorer"]);
        assert_eq!(ids("PRE pane"), ["preview_pane"]);
        assert_eq!(ids("view"), ["hidden", "preview_pane"]);
        assert_eq!(ids("new"), ["new_tab"]);
        assert_eq!(ids("tab file"), ["new_tab"]);
        assert_eq!(ids("zzz"), Vec::<String>::new());
        // a name starting with what's typed comes first
        let all = vec![entry("a", "View: Show the preview"), entry("b", "View: Preview pane")];
        assert_eq!(filter(&all, "preview").into_iter().map(|m| m.id.to_string()).collect::<Vec<_>>(), ["b", "a"]);
    }
}
