//! Flat view: every file under a folder, in one list (View ▸ All files in subfolders). The
//! place is "::flat:" + the folder; each file keeps its own folder (shown after its name,
//! from the top folder down). Read only when asked for, on the listing's thread, a few
//! folders at once; links and junctions aren't followed.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use burrow_core::listing::Item;

pub const PREFIX: &str = "::flat:";
/// Files listed at most (a whole drive would otherwise take a long while and much memory).
pub const LIMIT: usize = 100_000;

pub fn of_place(path: &str) -> Option<&str> {
    path.strip_prefix(PREFIX).filter(|r| !r.is_empty())
}

pub fn place(folder: &str) -> String {
    format!("{PREFIX}{folder}")
}

/// Where a file is, shown after its name: its folder below the top one ("" at the top).
pub fn shown_place<'a>(root: &str, parent: &'a str) -> &'a str {
    let root = root.trim_end_matches('\\');
    match parent.get(..root.len()) {
        Some(head) if head.eq_ignore_ascii_case(root) => parent[root.len()..].trim_start_matches('\\'),
        _ => parent,
    }
}

/// The files under `root`: (their folder, the file). Touches the disk: on a thread.
pub fn items(root: &str, show_hidden: bool) -> Vec<(String, Item)> {
    let found: Mutex<Vec<(String, Item)>> = Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    burrow_core::walk::run(root, 4, show_hidden, &cancel, |dir, entries| {
        let files: Vec<(String, Item)> = entries.iter().filter(|i| !i.is_dir()).map(|i| (dir.to_string(), i.clone())).collect();
        let mut f = found.lock().unwrap_or_else(|e| e.into_inner());
        f.extend(files);
        if f.len() >= LIMIT {
            f.truncate(LIMIT);
            cancel.store(true, Ordering::Relaxed);
        }
    });
    found.into_inner().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    #[test]
    fn places() {
        assert_eq!(super::of_place("::flat:C:\\x"), Some("C:\\x"));
        assert_eq!(super::of_place("::flat:"), None);
        assert_eq!(super::shown_place("C:\\x", "C:\\X\\a\\b"), "a\\b");
        assert_eq!(super::shown_place("C:\\x\\", "C:\\x"), "");
        assert_eq!(super::shown_place("C:\\", "C:\\a"), "a");
        assert_eq!(super::shown_place("D:\\y", "C:\\a"), "C:\\a");
    }
}
