//! Typing searches subfolders too (part 8.8), as in the Python app: the typed text filters
//! the open folder at once; after a pause in typing, Everything (when it's running) or
//! Burrow's own search (the core, on a few threads) looks in every folder under it, and the
//! matches replace the list, each with the subfolder it's in. Clearing the text brings the
//! folder back.

use std::sync::Arc;

use burrow_core::listing::Item;
use burrow_core::search::{self, Hit, Query, Search};

use super::*;
use crate::everything::{self, Found};
use crate::files::later;

/// A pause in typing this long starts the search.
const PAUSE: Duration = Duration::from_millis(150);
/// Burrow's own search adds what it found this often.
const POLL: Duration = Duration::from_millis(100);
/// At most this many matches.
const LIMIT: usize = 2000;

#[derive(Default)]
pub struct Find {
    /// the newest search (answers for older ones are dropped)
    token: u64,
    /// the list shows search results, not the folder
    pub searched: bool,
    /// still looking
    pub running: bool,
    /// the newest search's first matches replace the list (an older search's matches may be
    /// showing)
    fresh: bool,
    timer: Timer,
    /// Burrow's own search, to stop it
    search: Option<Arc<Search>>,
}

fn enabled(s: &State) -> bool {
    s.settings.bool("everything_search", true) && !s.folder.is_empty()
}

/// The filter text changed (inside `with`).
pub fn filter_changed(s: &mut State) {
    if !s.filter.is_empty() && enabled(s) {
        s.find.timer.start(TimerMode::SingleShot, PAUSE, run);
    } else if s.filter.is_empty() && s.find.searched {
        stop(s);
        later(refresh); // back to the folder itself
    } else {
        stop(s);
    }
}

/// No more searching (the text cleared, another folder, another tab).
pub fn stop(s: &mut State) {
    s.find.token += 1;
    s.find.timer.stop();
    if let Some(x) = s.find.search.take() {
        x.cancel();
    }
    s.find.searched = false;
    s.find.running = false;
}

/// Searches the open folder and everything under it for the filter text.
pub fn run() {
    let go = with(|s, ui| {
        if s.filter.trim().is_empty() || !enabled(s) || crate::home::is_virtual(&s.folder) {
            return None;
        }
        s.find.token += 1;
        if let Some(x) = s.find.search.take() {
            x.cancel();
        }
        s.find.running = true;
        s.find.fresh = true;
        update_status(s, ui);
        probe(s, ui);
        Some((s.find.token, s.folder.clone(), s.filter.trim().to_string(), s.show_hidden))
    });
    let Some((token, folder, text, hidden)) = go else { return };
    if everything::running() {
        let request = everything::REQUEST_FULL_PATH | everything::REQUEST_SIZE | everything::REQUEST_DATE_MODIFIED;
        everything::query(everything::under(&folder, &text), request, LIMIT as u32, move |found| match found {
            Some(found) => {
                let entries = from_everything(&folder, found);
                post(token, entries, true);
            }
            None => own(token, folder, text, hidden), // no answer: look ourselves
        });
    } else {
        own(token, folder, text, hidden);
    }
}

/// The subfolder of `root` that `path` is in ("" right in it).
fn place(root: &str, path: &str) -> String {
    let parent = fileops::parent_of(path);
    let root = root.trim_end_matches('\\');
    if parent.trim_end_matches('\\').eq_ignore_ascii_case(root) {
        return String::new();
    }
    parent.get(root.len() + 1..).filter(|_| parent.len() > root.len()).unwrap_or(parent).to_string()
}

fn from_hits(root: &str, hits: Vec<Hit>) -> Vec<Entry> {
    let kinds = &shell::KINDS;
    let mut entries: Vec<Entry> = hits
        .into_iter()
        .map(|h| {
            let mut e = Entry::new(h.item, |ext, dir| kinds.type_name(ext, dir));
            e.place = place(root, &h.path);
            e
        })
        .collect();
    prepare(&mut entries);
    entries
}

fn from_everything(root: &str, found: Vec<Found>) -> Vec<Entry> {
    let kinds = &shell::KINDS;
    let mut entries: Vec<Entry> = found
        .into_iter()
        .map(|f| {
            let item = Item {
                name: fileops::file_name(&f.path).to_string(),
                attrs: if f.is_dir { 0x10 } else { 0 },
                size: f.size.unwrap_or(0),
                mtime: f.mtime.unwrap_or(0.0),
                ctime: 0.0,
                atime: 0.0,
            };
            let mut e = Entry::new(item, |ext, dir| kinds.type_name(ext, dir));
            e.place = place(root, &f.path);
            e.sized = f.is_dir && f.size.is_some(); // Everything knows folder sizes too
            e
        })
        .collect();
    prepare(&mut entries);
    entries
}

/// Burrow's own search: the core walks the folders on a few threads; what it found so far is
/// added every POLL, by a thread of its own (type names and icons aren't looked up on the
/// window's thread).
fn own(token: u64, folder: String, text: String, hidden: bool) {
    let search = search::start(&folder, Query::new(&text), hidden, LIMIT, 4);
    let handle = search.clone();
    let _ = slint::invoke_from_event_loop(move || {
        with(|s, _| if s.find.token == token { s.find.search = Some(handle) } else { handle.cancel() })
    });
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        loop {
            if search.cancelled() {
                return;
            }
            let (hits, done) = search.take();
            if !hits.is_empty() || done {
                post(token, from_hits(&folder, hits), done);
            }
            if done {
                return;
            }
            std::thread::sleep(POLL);
        }
    });
}

fn post(token: u64, entries: Vec<Entry>, done: bool) {
    let _ = slint::invoke_from_event_loop(move || found(token, entries, done));
}

/// Matches arrived: the first ones replace the list, later ones are added.
fn found(token: u64, mut entries: Vec<Entry>, done: bool) {
    with(|s, ui| {
        if token != s.find.token || s.filter.is_empty() {
            return; // typed on, cleared, or went elsewhere
        }
        let first = s.find.fresh || !s.find.searched;
        let keep = if first { Keep::default() } else { keep_now(s, ui) };
        if first {
            s.entries = entries;
            s.find.searched = true;
            s.find.fresh = false;
        } else {
            s.entries.append(&mut entries);
        }
        if done {
            s.find.running = false;
            s.find.search = None;
        }
        let how = crate::layout::sort_now(s);
        folder::sort(&mut s.entries, how);
        let current = if first { 0 } else { ui.get_current() };
        show(s, ui, &keep, current);
        if first {
            ui.invoke_scroll_top();
        }
        probe(s, ui);
    })
}

/// For the status bar: what the search found, or that it's looking.
pub fn status(s: &State) -> Option<String> {
    let n = s.view.len();
    match (s.find.searched, s.find.running) {
        (true, true) => Some(format!("{} found so far · searching subfolders…", folder::thousands(n))),
        (true, false) if n >= LIMIT => Some(format!("{} found (the first {LIMIT}: type more to narrow it down)", folder::thousands(n))),
        (true, false) => Some(format!("{} found in this folder and its subfolders", folder::thousands(n))),
        _ => None,
    }
}

/// For the probe.
pub fn probe_lines(s: &State) -> String {
    let places: Vec<&str> = s.view.iter().map(|&i| s.entries[i].place.as_str()).collect();
    let sizes: Vec<String> = s.entries.iter().filter(|e| e.is_dir && e.sized).map(|e| format!("{}:{}", e.name, e.size)).collect();
    format!("searched={}\nsearching={}\nplaces={}\ndir_sizes={}\n", s.find.searched as u8, s.find.running as u8, places.join("|"), sizes.join("|"))
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn where_a_match_is() {
        assert_eq!(place(r"C:\d", r"C:\d\a.txt"), "");
        assert_eq!(place(r"C:\d\", r"C:\d\a.txt"), "");
        assert_eq!(place(r"C:\d", r"C:\d\Photos\2024\a.jpg"), r"Photos\2024");
        assert_eq!(place(r"C:\", r"C:\x\a.txt"), "x");
        assert_eq!(place(r"c:\D", r"C:\d\x\a.txt"), "x");
    }
}
