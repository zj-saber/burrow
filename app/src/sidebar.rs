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
    /// mapped network drives (from the drive list), network locations, and the network icon
    net_drives: Vec<PlaceData>,
    net_places: Vec<PlaceData>,
    server_icon: slint::Image,
    /// the cloud folders, kept while the section is hidden
    cloud: Vec<PlaceData>,
}

fn data(p: Place) -> PlaceData {
    PlaceData {
        label: p.label.into(),
        path: p.path.into(),
        icon: p.icon.map(|i| i.image()).unwrap_or_default(),
        has_space: p.used.is_some(),
        used: p.used.unwrap_or_default(),
        can_eject: p.eject,
        ..Default::default()
    }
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
    is_bookmarked_path(s, &s.folder)
}

pub fn is_bookmarked_path(s: &State, path: &str) -> bool {
    bookmarks(s).iter().any(|(_, p)| same(p, path))
}

/// Where a bookmark is in the list.
pub fn bookmark_index(s: &State, path: &str) -> Option<usize> {
    bookmarks(s).iter().position(|(_, p)| same(p, path))
}

pub fn show_bookmarks(s: &mut State, ui: &MainWindow) {
    // a folder's own icon would mean asking a disk (or an offline server): the plain one
    let icon = crate::image(s, "", true, IconSize::Small);
    let v = bookmarks(s).into_iter().map(|(name, path)| PlaceData { label: name.into(), path: path.into(), icon: icon.clone(), ..Default::default() }).collect();
    ui.set_bookmarks(model(v));
    paint(s, ui);
}

/// Bookmarks and places show their folder's color and its color tags, as the list does.
/// Tags are known at once; colors are read on a thread (a desktop.ini each) and drawn after.
pub fn paint(s: &State, ui: &MainWindow) {
    use slint::Model;
    let show_tags = s.settings.bool("show_tags", true);
    let store = crate::tags::store();
    let mut ask = Vec::new();
    for m in [ui.get_bookmarks(), ui.get_places()] {
        for i in 0..m.row_count() {
            let Some(mut p) = m.row_data(i) else { continue };
            let ids = if show_tags { store.get(&p.path) } else { &[] };
            let dot = |k: usize| ids.get(k).map(|t| crate::tags::color(t)).unwrap_or_default();
            let (n, t1, t2, t3) = (ids.len().min(3) as i32, dot(0), dot(1), dot(2));
            if (p.tag_n, p.tag1, p.tag2, p.tag3) != (n, t1, t2, t3) {
                (p.tag_n, p.tag1, p.tag2, p.tag3) = (n, t1, t2, t3);
                m.set_row_data(i, p.clone());
            }
            if !p.path.starts_with(r"\\") && !p.path.starts_with("::") && !p.path.is_empty() {
                ask.push(p.path.to_string());
            }
        }
    }
    drop(store);
    if crate::LITE || ask.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        const CLOUD: u32 = 0x1000 | 0x40000 | 0x400000;
        const MARKED: u32 = 0x1 | 0x4; // read-only or system: it may have a desktop.ini
        let found: Vec<(String, Option<usize>)> = ask
            .into_iter()
            .map(|p| {
                let a = crate::foldercolor::attrs(&p);
                let c = if a & MARKED != 0 && a & CLOUD == 0 { crate::foldercolor::color_now(&p) } else { None };
                (p, c)
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            crate::with(|_, ui| {
                for m in [ui.get_bookmarks(), ui.get_places()] {
                    for i in 0..m.row_count() {
                        let Some(mut p) = m.row_data(i) else { continue };
                        let Some(c) = found.iter().find(|(f, _)| same(f, &p.path)).map(|(_, c)| *c) else { continue };
                        if p.colored != c.is_some() || c.is_some() {
                            p.colored = c.is_some();
                            p.color_icon = c.map(|c| crate::foldercolor::image(c, IconSize::Small)).unwrap_or_default();
                            m.set_row_data(i, p);
                        }
                    }
                }
            })
        });
    });
}

/// The sections a click on their heading folds (the Python app's keys, kept in the same
/// setting, so both apps fold the same ones).
pub const SECTIONS: &[&str] = &["bookmarks", "shelf", "places", "cloud", "tags", "pc", "network"];

pub fn folded(s: &State) -> Vec<String> {
    s.settings.value("sidebar_collapsed").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect()).unwrap_or_default()
}

pub fn show_folded(s: &State, ui: &MainWindow) {
    let f = folded(s);
    let on = |k: &str| f.iter().any(|x| x == k);
    ui.set_fold_bookmarks(on("bookmarks"));
    ui.set_fold_places(on("places"));
    ui.set_fold_cloud(on("cloud"));
    ui.set_fold_tags(on("tags"));
    ui.set_fold_shelf(on("shelf"));
    ui.set_fold_pc(on("pc"));
    ui.set_fold_network(on("network"));
}

/// A section's heading clicked: it folds away, or comes back.
pub fn fold(s: &mut State, ui: &MainWindow, key: &str) {
    if !SECTIONS.contains(&key) {
        return;
    }
    let mut f = folded(s);
    if let Some(i) = f.iter().position(|x| x == key) {
        f.remove(i);
    } else {
        f.push(key.to_string());
    }
    s.settings.set("sidebar_collapsed", Value::Array(f.into_iter().map(Value::String).collect()));
    crate::save_soon(s);
    show_folded(s, ui);
}

/// Ctrl+B: bookmarks the open folder, or takes its bookmark away.
pub fn toggle(s: &mut State, ui: &MainWindow) {
    let folder = s.folder.clone();
    toggle_path(s, ui, &folder);
}

/// Bookmarks a folder, or takes its bookmark away (Ctrl+B, or the sidebar's right-click).
pub fn toggle_path(s: &mut State, ui: &MainWindow, path: &str) {
    if path.is_empty() {
        return;
    }
    let mut list: Vec<Value> = s.settings.value("bookmarks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let before = list.len();
    list.retain(|b| !b.get("path").and_then(|p| p.as_str()).is_some_and(|p| same(p, path)));
    let name = folder::display_name(path);
    let removed = list.len() != before;
    let text = if !removed {
        list.push(json!({ "name": name, "path": path }));
        format!("Bookmarked {name}")
    } else {
        format!("Bookmark removed: {name}")
    };
    s.settings.set("bookmarks", Value::Array(list));
    crate::save_soon(s);
    crate::quickaccess::changed(s, removed.then(|| path.to_string()));
    show_bookmarks(s, ui);
    crate::message(s, ui, text);
}

/// A bookmark dragged from place `from` to before place `to` (`to` may be the end).
pub fn move_bookmark(from: i32, to: i32) {
    crate::with(|s, ui| {
        let mut list: Vec<Value> = s.settings.value("bookmarks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let (from, to) = (from.max(0) as usize, to.max(0) as usize);
        if from >= list.len() {
            return;
        }
        let b = list.remove(from);
        let to = if to > from { to - 1 } else { to }.min(list.len());
        list.insert(to, b);
        s.settings.set("bookmarks", Value::Array(list));
        crate::save_soon(s);
        crate::quickaccess::changed(s, None);
        show_bookmarks(s, ui);
        crate::probe(s, ui);
    })
}

/// A folder of a local drive was read, and with it the drive's space: its bar follows.
pub fn drive_space(ui: &MainWindow, path: &str, space: Option<(u64, u64)>) {
    use slint::Model;
    let Some(used) = space.and_then(shell::used_of) else { return };
    let drives = ui.get_drives();
    for i in 0..drives.row_count() {
        let Some(mut d) = drives.row_data(i) else { continue };
        if d.has_space && path.len() >= 3 && d.path.eq_ignore_ascii_case(&path[..3]) {
            if (d.used - used).abs() > 0.0005 {
                d.used = used;
                drives.set_row_data(i, d);
            }
            return;
        }
    }
}

/// The drives arrived: the local ones go under This PC, mapped network drives under Network.
pub fn set_drives(s: &mut State, ui: &MainWindow, drives: Vec<Place>) {
    let (net, local): (Vec<Place>, Vec<Place>) = drives.into_iter().partition(|d| d.offline || shell::is_remote(&d.path));
    ui.set_drives(model(local.into_iter().map(data).collect()));
    s.sidebar.net_drives = net.into_iter().map(data).collect();
    show_network(s, ui);
}

pub fn set_server_icon(s: &mut State, ui: &MainWindow, icon: Option<shell::RawIcon>) {
    s.sidebar.server_icon = icon.map(|i| i.image()).unwrap_or_default();
    show_network(s, ui);
}

/// Your network locations (Explorer's "Add a network location"): under Network, after the drives.
pub fn set_net_places(s: &mut State, ui: &MainWindow, places: Vec<Place>) {
    s.sidebar.net_places = places.into_iter().map(data).collect();
    show_network(s, ui);
}

pub fn set_cloud(s: &mut State, ui: &MainWindow, cloud: Vec<Place>) {
    s.sidebar.cloud = cloud.into_iter().map(data).collect();
    show_cloud(s, ui);
}

pub fn show_cloud(s: &State, ui: &MainWindow) {
    let on = s.settings.bool("sidebar_cloud", true) && !crate::LITE;
    ui.set_cloud(model(if on { s.sidebar.cloud.clone() } else { vec![] }));
}

/// A drive's name in the sidebar ("BLACK (G:)").
pub fn drive_label(ui: &MainWindow, root: &str) -> Option<String> {
    use slint::Model;
    ui.get_drives().iter().find(|d| d.path.eq_ignore_ascii_case(root)).map(|d| d.label.to_string())
}

pub fn show_network(s: &State, ui: &MainWindow) {
    if !s.settings.bool("sidebar_network", true) || crate::LITE {
        ui.set_network(model(vec![]));
        return;
    }
    let mut v = s.sidebar.net_drives.clone();
    v.extend(s.sidebar.net_places.iter().cloned());
    for server in s.settings.strings("recent_servers").into_iter().filter(|p| folder::is_server(p)).take(8) {
        v.push(PlaceData { label: server[2..].into(), path: server.into(), icon: s.sidebar.server_icon.clone(), ..Default::default() });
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

/// A round dot of a tag's color, for the sidebar and menus.
pub fn dot_image(c: slint::Color) -> slint::Image {
    const N: u32 = 32;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(N, N);
    let (r, g, b) = (c.red(), c.green(), c.blue());
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % N) as f32 + 0.5, (i as u32 / N) as f32 + 0.5);
        let d = ((x - 16.0).powi(2) + (y - 16.0).powi(2)).sqrt();
        let a = (11.5 - d + 0.5).clamp(0.0, 1.0); // a circle 23 px across, smooth edge
        *px = slint::Rgba8Pixel { r, g, b, a: (a * 255.0) as u8 };
    }
    slint::Image::from_rgba8(buf)
}

/// The Tags section: each tag in use, with how many items have it (a click lists them).
pub fn show_tags(s: &State, ui: &MainWindow) {
    let on = s.settings.bool("sidebar_tags", true) && s.settings.bool("show_tags", true);
    ui.set_tags_on(on);
    let rows: Vec<PlaceData> = if on {
        let store = crate::tags::store();
        crate::tags::TAGS
            .iter()
            .filter_map(|(id, name, _)| {
                let n = store.count(id);
                (n > 0).then(|| PlaceData {
                    label: format!("{name}  ·  {n}").into(),
                    path: format!("{}{id}", crate::tags::PREFIX).into(),
                    icon: dot_image(crate::tags::color(id)),
                    ..Default::default()
                })
            })
            .collect()
    } else {
        vec![]
    };
    ui.set_tags(model(rows));
}

/// For the probe: each section's labels.
pub fn probe_lines(ui: &MainWindow) -> String {
    use slint::Model;
    let names = |m: ModelRc<PlaceData>| m.iter().map(|p| p.label.to_string()).collect::<Vec<_>>().join("|");
    // each bookmark's folder color and tags: "name:c:1" (c: colored, -: not; how many tags)
    let marks = ui.get_bookmarks().iter().map(|p| format!("{}:{}:{}", p.label, if p.colored { "c" } else { "-" }, p.tag_n)).collect::<Vec<_>>().join("|");
    format!(
        "side_marks={marks}\nbookmarks={}\ntags_side={}\ncloud={}\nnetwork={}\nside_drives={}\n",
        names(ui.get_bookmarks()),
        names(ui.get_tags()),
        names(ui.get_cloud()),
        names(ui.get_network()),
        names(ui.get_drives())
    ) + &format!(
        "drive_used={}\ndrive_eject={}\nfolded={}\n",
        ui.get_drives().iter().filter(|d| d.has_space).map(|d| format!("{}{:.3}", d.path, d.used)).collect::<Vec<_>>().join("|"),
        ui.get_drives().iter().filter(|d| d.can_eject).map(|d| d.path.to_string()).collect::<Vec<_>>().join("|"),
        [("bookmarks", ui.get_fold_bookmarks()), ("shelf", ui.get_fold_shelf()), ("places", ui.get_fold_places()), ("cloud", ui.get_fold_cloud()), ("tags", ui.get_fold_tags()), ("pc", ui.get_fold_pc()), ("network", ui.get_fold_network())]
            .into_iter()
            .filter(|(_, on)| *on)
            .map(|(k, _)| k)
            .collect::<Vec<_>>()
            .join("|")
    )
}
