//! Color tags (as on a Mac) for any file or folder: the Python app's, in the same file
//! (%APPDATA%\Burrow\tags.json, {"version": 1, "items": {path: [tag ids]}}), so tags set in
//! either app show in both. A lookup is one map access, so the list's dots cost nothing.
//! Renames, moves, copies and deletes done in Burrow carry the tags along (undo.rs tells us);
//! changes made elsewhere leave an old entry behind, which a tag's list skips.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use serde_json::{json, Map, Value};

/// id, name, color (the Python app's)
pub const TAGS: [(&str, &str, u32); 7] = [
    ("red", "Red", 0xe5484d),
    ("orange", "Orange", 0xf76b15),
    ("yellow", "Yellow", 0xf5c518),
    ("green", "Green", 0x30a46c),
    ("blue", "Blue", 0x3e8ef7),
    ("purple", "Purple", 0x8e4ec6),
    ("gray", "Gray", 0x8b8d98),
];
/// A tag's list is a place: "::tag:red".
pub const PREFIX: &str = "::tag:";

fn order(id: &str) -> Option<usize> {
    TAGS.iter().position(|t| t.0 == id)
}

pub fn name(id: &str) -> Option<&'static str> {
    TAGS.iter().find(|t| t.0 == id).map(|t| t.1)
}

pub fn color(id: &str) -> slint::Color {
    let c = TAGS.iter().find(|t| t.0 == id).map(|t| t.2).unwrap_or(0x8b8d98);
    slint::Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// The tag a place shows ("::tag:red" → "red").
pub fn of_place(path: &str) -> Option<&str> {
    path.strip_prefix(PREFIX).filter(|t| order(t).is_some())
}

/// The path as the index keys it: normalized, lower case (Python's normcase(normpath())).
pub fn key(path: &str) -> String {
    crate::folder::normalize(path).to_lowercase()
}

#[derive(Default)]
pub struct Store {
    /// key → tag ids (in TAGS' order)
    items: HashMap<String, Vec<String>>,
    /// key → the path as written
    paths: HashMap<String, String>,
}

impl Store {
    pub fn from_json(v: &Value) -> Store {
        let mut s = Store::default();
        if let Some(items) = v.get("items").and_then(|i| i.as_object()) {
            for (path, tags) in items {
                let mut ids: Vec<String> = tags.as_array().into_iter().flatten().filter_map(|t| t.as_str()).filter(|t| order(t).is_some()).map(String::from).collect();
                ids.sort_by_key(|t| order(t));
                ids.dedup();
                if !ids.is_empty() {
                    let k = key(path);
                    s.items.insert(k.clone(), ids);
                    s.paths.insert(k, path.clone());
                }
            }
        }
        s
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        let mut keys: Vec<&String> = self.items.keys().collect();
        keys.sort();
        for k in keys {
            m.insert(self.paths[k].clone(), json!(self.items[k]));
        }
        json!({ "version": 1, "items": m })
    }

    pub fn get(&self, path: &str) -> &[String] {
        if self.items.is_empty() {
            return &[];
        }
        self.items.get(&key(path)).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn paths_with(&self, tag: &str) -> Vec<String> {
        let mut v: Vec<String> = self.items.iter().filter(|(_, t)| t.iter().any(|x| x == tag)).map(|(k, _)| self.paths[k].clone()).collect();
        v.sort_by_key(|p| p.to_lowercase());
        v
    }

    pub fn count(&self, tag: &str) -> usize {
        self.items.values().filter(|t| t.iter().any(|x| x == tag)).count()
    }

    pub fn set(&mut self, paths: &[String], tag: &str, on: bool) {
        for p in paths {
            let k = key(p);
            let mut cur = self.items.remove(&k).unwrap_or_default();
            cur.retain(|t| t != tag);
            if on {
                cur.push(tag.to_string());
                cur.sort_by_key(|t| order(t));
            }
            if cur.is_empty() {
                self.paths.remove(&k);
            } else {
                self.items.insert(k.clone(), cur);
                self.paths.entry(k).or_insert_with(|| crate::folder::normalize(p)); // spelled as first tagged
            }
        }
    }

    pub fn clear(&mut self, paths: &[String]) {
        for p in paths {
            let k = key(p);
            self.items.remove(&k);
            self.paths.remove(&k);
        }
    }

    /// `old` and everything under it now at `new` (or copied there): their tags too.
    pub fn moved(&mut self, old: &str, new: &str, keep_old: bool) -> bool {
        let (ok, nk) = (key(old), key(new));
        let (old_n, new_n) = (crate::folder::normalize(old), crate::folder::normalize(new));
        let under: Vec<String> = self.items.keys().filter(|k| **k == ok || k.starts_with(&format!("{ok}\\"))).cloned().collect();
        for k in &under {
            let rest = self.paths[k].get(old_n.len()..).unwrap_or("").to_string();
            let dest = format!("{nk}{}", &k[ok.len()..]);
            let ids = self.items[k].clone();
            if !keep_old {
                self.items.remove(k);
                self.paths.remove(k);
            }
            self.items.insert(dest.clone(), ids);
            self.paths.insert(dest, format!("{new_n}{rest}"));
        }
        !under.is_empty()
    }

    pub fn deleted(&mut self, paths: &[String]) -> bool {
        let gone: Vec<String> = paths.iter().map(|p| key(p)).collect();
        let before = self.items.len();
        self.items.retain(|k, _| !gone.iter().any(|g| k == g || k.starts_with(&format!("{g}\\"))));
        let items = &self.items;
        self.paths.retain(|k, _| items.contains_key(k));
        self.items.len() != before
    }
}

fn file() -> PathBuf {
    let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home()));
    dir.join("Burrow").join("tags.json")
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| {
    let v = std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_str::<Value>(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}')).ok())
        .unwrap_or(Value::Null);
    Mutex::new(Store::from_json(&v))
});

/// The tags, for a look (a short lock: the window's thread uses it).
pub fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

fn save() {
    let text = serde_json::to_string_pretty(&store().to_json()).unwrap_or_default();
    let f = file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = f.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &f);
    }
}

/// Tags changed: saved, and the list, the sidebar and a tag's list show it.
fn changed() {
    save();
    crate::files::later(|| {
        let tag_view = crate::with(|s, ui| {
            crate::sidebar::show_tags(s, ui);
            crate::sidebar::paint(s, ui);
            crate::redraw_rows(s, ui);
            crate::probe(s, ui);
            of_place(&s.folder).is_some()
        });
        if tag_view {
            crate::refresh();
        }
    });
}

pub fn set(paths: &[String], tag: &str, on: bool) {
    store().set(paths, tag, on);
    changed();
}

pub fn clear(paths: &[String]) {
    store().clear(paths);
    changed();
}

/// Burrow renamed or moved these (old, new): their tags go along.
pub fn moved(pairs: &[(String, String)]) {
    let mut any = false;
    for (o, n) in pairs {
        any |= store().moved(o, n, false);
    }
    if any {
        changed();
    }
}

/// Burrow copied these (source, copy): the copies get the tags too.
pub fn copied(pairs: &[(String, String)]) {
    let mut any = false;
    for (o, n) in pairs {
        any |= store().moved(o, n, true);
    }
    if any {
        changed();
    }
}

pub fn deleted(paths: &[String]) {
    if store().deleted(paths) {
        changed();
    }
}

/// A tag's list: what's tagged and still there (on a thread: each is looked at).
pub fn items(tag: &str) -> Vec<(String, burrow_core::listing::Item)> {
    use std::os::windows::fs::MetadataExt;
    let paths = store().paths_with(tag);
    let secs = |ft: u64| if ft == 0 { 0.0 } else { (ft as f64 - 116_444_736_000_000_000.0) / 10_000_000.0 };
    paths
        .into_iter()
        .filter_map(|p| {
            let m = std::fs::metadata(&p).ok()?;
            let parent = crate::folder::parent(&p)?;
            let item = burrow_core::listing::Item {
                name: crate::folder::display_name(&p),
                attrs: m.file_attributes(),
                size: if m.is_dir() { 0 } else { m.file_size() },
                mtime: secs(m.last_write_time()),
                ctime: secs(m.creation_time()),
                atime: secs(m.last_access_time()),
            };
            Some((parent, item))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn set_get_and_json() {
        let mut s = Store::default();
        s.set(&paths(&[r"C:\Work\a.txt", r"C:\Work\Photos"]), "blue", true);
        s.set(&paths(&[r"c:\work\a.txt"]), "red", true);
        assert_eq!(s.get(r"C:\WORK\A.TXT"), ["red", "blue"]);
        assert_eq!(s.count("blue"), 2);
        assert_eq!(s.paths_with("red"), [r"C:\Work\a.txt"]);
        let back = Store::from_json(&s.to_json());
        assert_eq!(back.get(r"C:\Work\Photos"), ["blue"]);
        s.set(&paths(&[r"C:\Work\a.txt"]), "red", false);
        s.set(&paths(&[r"C:\Work\a.txt"]), "blue", false);
        assert!(s.get(r"C:\Work\a.txt").is_empty());
        // the Python app's file: unknown tags dropped, order fixed
        let py = Store::from_json(&json!({"version": 1, "items": {"D:\\x": ["green", "pink", "red"]}}));
        assert_eq!(py.get("d:\\X"), ["red", "green"]);
    }

    #[test]
    fn moves_copies_deletes() {
        let mut s = Store::default();
        s.set(&paths(&[r"C:\A", r"C:\A\b.txt", r"C:\AB"]), "green", true);
        assert!(s.moved(r"C:\A", r"D:\New", false));
        assert_eq!(s.paths_with("green"), [r"C:\AB", r"D:\New", r"D:\New\b.txt"]);
        s.moved(r"D:\New\b.txt", r"E:\c.txt", true);
        assert_eq!(s.count("green"), 4);
        assert!(s.deleted(&paths(&[r"D:\New"])));
        assert_eq!(s.paths_with("green"), [r"C:\AB", r"E:\c.txt"]);
        assert!(!s.deleted(&paths(&[r"Z:\none"])));
    }

    #[test]
    fn places() {
        assert_eq!(of_place("::tag:red"), Some("red"));
        assert_eq!(of_place("::tag:pink"), None);
        assert_eq!(of_place("C:\\"), None);
    }
}
