//! Home: your folders, and your drives with how much room each has left (like Explorer's
//! "This PC"). It's a place like a folder ("::drives"): it has a tab, history and F5, and the
//! list under it is empty, so nothing can be pasted, made or dropped there.

use crate::{shell, HomeCard, MainWindow};
use slint::{Model, ModelRc, VecModel};

/// Home's path: the Python app's name for its This PC page, so both read the same session.
pub const HOME: &str = "::drives";

/// The Home page, by any of its names: the Python app's "::drives" (This PC), what a typed
/// address might say, or a saved "::this-pc".
pub fn is_home(path: &str) -> bool {
    matches!(path.trim().to_lowercase().as_str(), "::home" | "::drives" | "::this-pc" | "home" | "this pc" | "computer" | "my computer")
}

/// A place a path can't be: Home, Network… (no files go there).
pub fn is_virtual(path: &str) -> bool {
    path.starts_with("::")
}

/// "C:\" and the like: going up from one goes Home.
pub fn is_drive_root(path: &str) -> bool {
    let b = path.as_bytes();
    (b.len() == 2 || b.len() == 3) && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || b[2] == b'\\')
}

/// Where Up goes from `path`: its folder; from a drive, Home.
pub fn up_of(path: &str) -> Option<String> {
    if let Some(root) = crate::flat::of_place(path) {
        return Some(root.to_string()); // flat view: back to its folder
    }
    if crate::usage::of_place(path).is_some() {
        return crate::usage::up_of(path); // the map one folder up
    }
    if crate::rclone::of_place(path).is_some() {
        return crate::rclone::up_of(path);
    }
    if crate::arcview::of_place(path).is_some() {
        return crate::arcview::up_of(path); // inside an archive: up inside it, then out
    }
    crate::folder::parent(path).or_else(|| is_drive_root(path).then(|| HOME.to_string()))
}

/// "120 GB free of 931 GB".
pub fn space_text(free: u64, total: u64) -> String {
    format!("{} free of {}", crate::folder::human_size(free), crate::folder::human_size(total))
}

pub struct Card {
    label: String,
    path: String,
    icon: Option<shell::RawIcon>,
    space: Option<(u64, u64)>,
    detail: String,
}

pub struct Data {
    folders: Vec<Card>,
    drives: Vec<Card>,
}

/// Reads what Home shows (on a thread: drives can be slow to answer). Your folders, then your
/// cloud folders; your drives, mapped network drives (connected or not) and network
/// locations. Nothing here waits on the network: how full a share is comes later (`net_space`).
pub fn read() -> Data {
    let me = shell::home();
    let mut places = shell::places(true);
    if !crate::LITE {
        let cloud = shell::cloud_folders(true);
        places.extend(cloud.into_iter().filter(|c| !places.iter().any(|p| p.path.eq_ignore_ascii_case(&c.path))).collect::<Vec<_>>());
    }
    let folders = places
        .into_iter()
        .filter(|p| !p.path.eq_ignore_ascii_case(&me)) // your user folder: Home's own place
        .map(|p| Card { icon: shell::folder_big_icon(&p.path), label: p.label, path: p.path, space: None, detail: String::new() })
        .collect();
    let mut drives: Vec<Card> = shell::drives(true)
        .into_iter()
        .map(|d| {
            if d.offline {
                return Card { icon: shell::offline_drive_big_icon(), label: d.label, path: d.path, space: None, detail: "Not connected".into() };
            }
            // how full: drives whose space the sidebar reads (local ones); a network drive
            // could take a while to answer (its bar comes later)
            let space = d.used.and_then(|_| shell::disk_space(&d.path)).filter(|&(_, t)| t > 0);
            let detail = match space {
                Some((free, total)) => space_text(free, total),
                None if shell::is_remote(&d.path) => "Network drive".into(),
                None => String::new(),
            };
            Card { icon: shell::drive_big_icon(&d.path), label: d.label, path: d.path, space, detail }
        })
        .collect();
    if !crate::LITE {
        for p in shell::network_places(false) {
            drives.push(Card { icon: shell::share_big_icon(), detail: p.path.clone(), label: p.label, path: p.path, space: None });
        }
    }
    Data { folders, drives }
}

/// The network drives and shares Home shows, connected ones only: their space is asked next.
pub fn network_paths(ui: &MainWindow) -> Vec<String> {
    ui.get_home_drives()
        .iter()
        .filter(|d| !d.has_space && d.detail != "Not connected" && shell::is_remote(&d.path))
        .map(|d| d.path.to_string())
        .collect()
}

/// How full Home's network drives and shares are: each asked on a thread of its own, the
/// ones that answer within a few seconds get their bar (a computer that's off just doesn't).
pub fn net_space(paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let wait = std::time::Duration::from_secs(4);
        let asks: Vec<_> = paths.into_iter().map(|p| (p.clone(), std::thread::spawn(move || crate::network::space_within(&p, wait)))).collect();
        for (path, ask) in asks {
            let Some(space) = ask.join().ok().flatten().filter(|&(_, t)| t > 0) else { continue };
            let _ = slint::invoke_from_event_loop(move || {
                crate::with(|s, ui| {
                    let cards = ui.get_home_drives();
                    for i in 0..cards.row_count() {
                        let Some(mut c) = cards.row_data(i) else { continue };
                        if c.path.as_str() == path && !c.has_space {
                            c.has_space = true;
                            c.used = shell::used_of(space).unwrap_or(0.0);
                            c.detail = space_text(space.0, space.1).into();
                            cards.set_row_data(i, c);
                        }
                    }
                    crate::probe(s, ui);
                })
            });
        }
    });
}

fn model(cards: Vec<Card>) -> ModelRc<HomeCard> {
    ModelRc::new(VecModel::from(
        cards
            .into_iter()
            .map(|c| HomeCard {
                label: c.label.into(),
                path: c.path.into(),
                icon: c.icon.map(|i| i.image()).unwrap_or_default(),
                detail: c.detail.into(),
                has_space: c.space.is_some(),
                used: c.space.and_then(shell::used_of).unwrap_or(0.0),
            })
            .collect::<Vec<_>>(),
    ))
}

pub fn show(ui: &MainWindow, data: Data) {
    ui.set_home_folders(model(data.folders));
    ui.set_home_drives(model(data.drives));
    net_space(network_paths(ui));
}

/// The status bar's words on Home.
pub fn status(ui: &MainWindow) -> String {
    let n = ui.get_home_drives().row_count();
    format!("{n} {}", if n == 1 { "drive" } else { "drives" })
}

pub fn probe_lines(ui: &MainWindow) -> String {
    let drives: Vec<String> = ui
        .get_home_drives()
        .iter()
        .map(|d| if d.has_space { format!("{}:{:.3}:{}", d.path, d.used, d.detail) } else { format!("{}:-:{}", d.path, d.detail) })
        .collect();
    let folders: Vec<String> = ui.get_home_folders().iter().map(|f| f.label.to_string()).collect();
    format!("home_shown={}\nhome_drives={}\nhome_folders={}\n", (ui.get_folder() == HOME) as u8, drives.join("|"), folders.join("|"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for p in ["::home", "::drives", "::this-pc", "Home", "This PC", " computer "] {
            assert!(is_home(p), "{p}");
        }
        for p in ["C:\\", "C:\\home", "::network", ""] {
            assert!(!is_home(p), "{p}");
        }
    }

    #[test]
    fn up() {
        assert_eq!(up_of("C:\\").as_deref(), Some(HOME));
        assert_eq!(up_of("D:").as_deref(), Some(HOME));
        assert_eq!(up_of("C:\\Users").as_deref(), Some("C:\\"));
        assert_eq!(up_of(HOME), None);
        assert_eq!(up_of("\\\\pc"), None);
        assert!(!is_drive_root("C:\\x"));
    }

    #[test]
    fn space() {
        assert_eq!(space_text(1 << 30, 4 << 30), "1.0 GB free of 4.0 GB");
    }
}
