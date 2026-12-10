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

/// Reads what Home shows (on a thread: drives can be slow to answer).
pub fn read() -> Data {
    let me = shell::home();
    let folders = shell::places(true)
        .into_iter()
        .filter(|p| !p.path.eq_ignore_ascii_case(&me)) // your user folder: Home's own place
        .map(|p| Card { icon: shell::folder_big_icon(&p.path), label: p.label, path: p.path, space: None, detail: String::new() })
        .collect();
    let drives = shell::drives(true)
        .into_iter()
        .map(|d| {
            // how full: drives whose space the sidebar reads (local ones); a network drive
            // could take a while to answer
            let space = d.used.and_then(|_| shell::disk_space(&d.path)).filter(|&(_, t)| t > 0);
            let detail = match space {
                Some((free, total)) => space_text(free, total),
                None if shell::is_remote(&d.path) => "Network drive".into(),
                None => String::new(),
            };
            Card { icon: shell::drive_big_icon(&d.path), label: d.label, path: d.path, space, detail }
        })
        .collect();
    Data { folders, drives }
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
