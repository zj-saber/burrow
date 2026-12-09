//! The sidebar's sections beyond Places and This PC: bookmarks (the same list as the Python
//! app's, in its settings), the cloud folders and the network (mapped drives, then the
//! computers opened lately).

use serde_json::{json, Value};
use slint::{ModelRc, VecModel};

use crate::shell::{self, IconSize, Place};
use crate::{folder, MainWindow, PlaceData, State};

/// What the sidebar keeps between updates.
#[derive(Default)]
pub struct Sidebar {
    /// mapped network drives (from the drive list) and the network icon, once read
    net_drives: Vec<PlaceData>,
    server_icon: slint::Image,
}

fn data(p: Place) -> PlaceData {
    PlaceData { label: p.label.into(), path: p.path.into(), icon: p.icon.map(|i| i.image()).unwrap_or_default() }
}

fn model(v: Vec<PlaceData>) -> ModelRc<PlaceData> {
    ModelRc::new(VecModel::from(v))
}

fn same(a: &str, b: &str) -> bool {
    folder::normalize(a).eq_ignore_ascii_case(&folder::normalize(b))
}

/// The bookmarks, as (name, path).
pub fn bookmarks(s: &State) -> Vec<(String, String)> {
    let Some(list) = s.settings.value("bookmarks").and_then(|v| v.as_array()) else { return vec![] };
    list.iter().filter_map(|b| Some((b.get("name")?.as_str()?.to_string(), b.get("path")?.as_str()?.to_string()))).collect()
}

pub fn is_bookmarked(s: &State) -> bool {
    bookmarks(s).iter().any(|(_, p)| same(p, &s.folder))
}

pub fn show_bookmarks(s: &mut State, ui: &MainWindow) {
    // a folder's own icon would mean asking a disk (or an offline server): the plain one
    let icon = crate::image(s, "", true, IconSize::Small);
    let v = bookmarks(s).into_iter().map(|(name, path)| PlaceData { label: name.into(), path: path.into(), icon: icon.clone() }).collect();
    ui.set_bookmarks(model(v));
}

/// Ctrl+B: bookmarks the open folder, or takes its bookmark away.
pub fn toggle(s: &mut State, ui: &MainWindow) {
    if s.folder.is_empty() {
        return;
    }
    let mut list: Vec<Value> = s.settings.value("bookmarks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let before = list.len();
    list.retain(|b| !b.get("path").and_then(|p| p.as_str()).is_some_and(|p| same(p, &s.folder)));
    let name = folder::display_name(&s.folder);
    let text = if list.len() == before {
        list.push(json!({ "name": name, "path": s.folder }));
        format!("Bookmarked {name}")
    } else {
        format!("Bookmark removed: {name}")
    };
    s.settings.set("bookmarks", Value::Array(list));
    crate::save_soon(s);
    show_bookmarks(s, ui);
    crate::message(s, ui, text);
}

/// The drives arrived: the local ones go under This PC, mapped network drives under Network.
pub fn set_drives(s: &mut State, ui: &MainWindow, drives: Vec<Place>) {
    let (net, local): (Vec<Place>, Vec<Place>) = drives.into_iter().partition(|d| shell::is_remote(&d.path));
    ui.set_drives(model(local.into_iter().map(data).collect()));
    s.sidebar.net_drives = net.into_iter().map(data).collect();
    show_network(s, ui);
}

pub fn set_server_icon(s: &mut State, ui: &MainWindow, icon: Option<shell::RawIcon>) {
    s.sidebar.server_icon = icon.map(|i| i.image()).unwrap_or_default();
    show_network(s, ui);
}

pub fn set_cloud(s: &State, ui: &MainWindow, cloud: Vec<Place>) {
    let on = s.settings.bool("sidebar_cloud", true);
    ui.set_cloud(model(if on { cloud.into_iter().map(data).collect() } else { vec![] }));
}

fn show_network(s: &State, ui: &MainWindow) {
    if !s.settings.bool("sidebar_network", true) {
        ui.set_network(model(vec![]));
        return;
    }
    let mut v = s.sidebar.net_drives.clone();
    for server in s.settings.strings("recent_servers").into_iter().filter(|p| folder::is_server(p)).take(8) {
        v.push(PlaceData { label: server[2..].into(), path: server.into(), icon: s.sidebar.server_icon.clone() });
    }
    ui.set_network(model(v));
}

/// A folder on another computer opened: that computer goes first under Network.
pub fn visited(s: &mut State, ui: &MainWindow) {
    let Some(rest) = s.folder.strip_prefix("\\\\") else { return };
    let name = rest.split('\\').next().unwrap_or("");
    if name.is_empty() {
        return;
    }
    let server = format!("\\\\{name}");
    let mut list = s.settings.strings("recent_servers");
    if list.first().is_some_and(|f| f.eq_ignore_ascii_case(&server)) {
        return;
    }
    list.retain(|f| !f.eq_ignore_ascii_case(&server));
    list.insert(0, server);
    list.truncate(8);
    s.settings.set("recent_servers", list);
    crate::save_soon(s);
    show_network(s, ui);
}

/// For the probe: each section's labels.
pub fn probe_lines(ui: &MainWindow) -> String {
    use slint::Model;
    let names = |m: ModelRc<PlaceData>| m.iter().map(|p| p.label.to_string()).collect::<Vec<_>>().join("|");
    format!(
        "bookmarks={}\ncloud={}\nnetwork={}\nside_drives={}\n",
        names(ui.get_bookmarks()),
        names(ui.get_cloud()),
        names(ui.get_network()),
        names(ui.get_drives())
    )
}
