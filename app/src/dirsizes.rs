//! Folder sizes in the Size column (part 8.8), from Everything, which keeps them indexed:
//! nothing walks the disk. The last sizes seen are kept in %APPDATA%\Burrow\sizes.json (the
//! same file as the Python app's) and show at once when a folder opens, even when Everything
//! isn't running; its fresh answer replaces them a few ms later.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use burrow_core::walk::join;
use serde_json::{Map, Value};

use super::*;
use crate::everything;

/// Folders remembered (the oldest go first), and sizes per folder.
const MAX_FOLDERS: usize = 1500;
const MAX_SIZES: usize = 3000;
/// Changes are written this long after the first one.
const SAVE_AFTER: Duration = Duration::from_secs(4);

static CACHE: Mutex<Option<Map<String, Value>>> = Mutex::new(None);
static SAVING: AtomicBool = AtomicBool::new(false);

fn file() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("burrow-test-none").join("sizes.json"); // never the user's
    }
    let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(shell::home()));
    dir.join("Burrow").join("sizes.json")
}

/// As Python's os.path.normcase: the cache's keys.
pub fn norm(p: &str) -> String {
    p.replace('/', "\\").to_lowercase()
}

fn key(folder: &str) -> String {
    norm(if folder.len() > 3 { folder.trim_end_matches('\\') } else { folder })
}

fn with_cache<R>(f: impl FnOnce(&mut Map<String, Value>) -> R) -> R {
    let mut c = CACHE.lock().unwrap();
    let map = c.get_or_insert_with(|| {
        std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default()
    });
    f(map)
}

fn known(key: &str) -> HashMap<String, u64> {
    with_cache(|c| {
        c.get(key)
            .and_then(Value::as_object)
            .map(|o| o.iter().filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n))).collect())
            .unwrap_or_default()
    })
}

/// Remembers a folder's sizes (as the newest); whether anything changed.
fn remember(key: &str, sizes: &HashMap<String, u64>) -> bool {
    with_cache(|c| {
        let new: Map<String, Value> = sizes.iter().take(MAX_SIZES).map(|(k, v)| (k.clone(), Value::from(*v))).collect();
        let new = Value::Object(new);
        let changed = c.get(key) != Some(&new);
        c.shift_remove(key);
        c.insert(key.to_string(), new);
        while c.len() > MAX_FOLDERS {
            let Some(oldest) = c.keys().next().cloned() else { break };
            c.shift_remove(&oldest);
        }
        changed
    })
}

fn save_soon() {
    if SAVING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(SAVE_AFTER);
        SAVING.store(false, Ordering::Release);
        let Ok(text) = with_cache(|c| serde_json::to_string(c)) else { return };
        let path = file();
        let tmp = path.with_extension("json.tmp");
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    });
}

/// Sizes for the folders in `folder`: the remembered ones at once, Everything's a few ms later.
pub fn request(folder: String) {
    std::thread::spawn(move || {
        let key = key(&folder);
        let known = known(&key);
        if !known.is_empty() {
            deliver(folder.clone(), known.clone());
        }
        if !everything::running() {
            return;
        }
        let ask = everything::subfolders(&folder);
        everything::query(ask, everything::REQUEST_FULL_PATH | everything::REQUEST_SIZE, u32::MAX, move |found| {
            let Some(found) = found else { return };
            let sizes: HashMap<String, u64> = found.into_iter().filter(|f| f.is_dir).filter_map(|f| f.size.map(|n| (norm(&f.path), n))).collect();
            if sizes.is_empty() || sizes == known {
                return;
            }
            if remember(&key, &sizes) {
                save_soon();
            }
            deliver(folder, sizes);
        });
    });
}

fn deliver(folder: String, sizes: HashMap<String, u64>) {
    let _ = slint::invoke_from_event_loop(move || with(|s, ui| apply(s, ui, &folder, &sizes)));
}

/// Fills in the sizes of the folders shown (only their rows change, unless the list is sorted
/// by size).
fn apply(s: &mut State, ui: &MainWindow, folder: &str, sizes: &HashMap<String, u64>) {
    if !s.folder.eq_ignore_ascii_case(folder) || s.find.searched {
        return;
    }
    let mut changed = vec![];
    for (i, e) in s.entries.iter_mut().enumerate().filter(|(_, e)| e.is_dir) {
        if let Some(&n) = sizes.get(&norm(&join(folder, &e.name))) {
            if !e.sized || e.size != n {
                e.size = n;
                e.sized = true;
                changed.push(i);
            }
        }
    }
    if changed.is_empty() {
        return;
    }
    if s.layout.sort.col == Column::Size {
        let keep = keep_now(s, ui);
        let how = crate::layout::sort_now(s);
        folder::sort(&mut s.entries, how);
        let current = ui.get_current();
        show(s, ui, &keep, current);
    } else {
        for (row, &i) in s.view.iter().enumerate() {
            if changed.contains(&i) {
                if let Some(mut r) = s.rows.row_data(row) {
                    r.size = folder::human_size(s.entries[i].size).into();
                    s.rows.set_row_data(row, r);
                }
            }
        }
        update_status(s, ui);
    }
    probe(s, ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_order() {
        assert_eq!(key(r"C:\Users\Me\"), r"c:\users\me");
        assert_eq!(key(r"C:\"), r"c:\");
        assert_eq!(norm("C:/A"), r"c:\a");
        // the newest folder goes last; the oldest are dropped first
        let a: HashMap<String, u64> = HashMap::from([("x".into(), 1)]);
        assert!(remember("test-key-1", &a));
        assert!(!remember("test-key-1", &a));
        assert_eq!(known("test-key-1").get("x"), Some(&1));
        with_cache(|c| assert_eq!(c.keys().last().map(String::as_str), Some("test-key-1")));
    }
}
