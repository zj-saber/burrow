//! Settings in %APPDATA%\Burrow\settings.json, the same file (and the same keys) as the
//! Python app's, so moving from one to the other keeps your tabs and choices.
//!
//! Only the keys this app changed are written, merged into the file as it is on disk at that
//! moment: whatever else is there (settings this app doesn't know yet, or ones another Burrow
//! changed meanwhile) is left alone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub struct Settings {
    file: PathBuf,
    data: Map<String, Value>,
    changed: BTreeMap<String, Value>,
}

fn read(file: &Path) -> Map<String, Value> {
    let Ok(bytes) = std::fs::read(file) else { return Map::new() };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}'); // a BOM (edited in PowerShell)
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

impl Settings {
    /// The user's settings file.
    pub fn load() -> Settings {
        let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home()));
        Settings::at(dir.join("Burrow").join("settings.json"))
    }

    pub fn at(file: PathBuf) -> Settings {
        Settings { data: read(&file), file, changed: BTreeMap::new() }
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.data.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    pub fn int(&self, key: &str, default: i64) -> i64 {
        self.data.get(key).and_then(Value::as_i64).unwrap_or(default)
    }

    pub fn string(&self, key: &str) -> String {
        self.data.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
    }

    /// A setting as it is in the file (layouts, presets: whole JSON objects).
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.data.get(key) {
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            _ => vec![],
        }
    }

    /// Changes a setting; true if it's different from before (then it needs saving).
    pub fn set(&mut self, key: &str, value: impl Into<Value>) -> bool {
        let value = value.into();
        if self.data.get(key) == Some(&value) {
            return false;
        }
        self.data.insert(key.to_string(), value.clone());
        self.changed.insert(key.to_string(), value);
        true
    }

    /// Writes what changed into the file (through a temporary file, so a crash never leaves
    /// half a file).
    pub fn save(&mut self) -> std::io::Result<()> {
        if self.changed.is_empty() {
            return Ok(());
        }
        let mut disk = read(&self.file);
        for (k, v) in &self.changed {
            disk.insert(k.clone(), v.clone());
        }
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.file.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&Value::Object(disk.clone()))?)?;
        std::fs::rename(&tmp, &self.file)?;
        self.data = disk;
        self.changed.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("burrow-settings-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("Burrow").join("settings.json")
    }

    #[test]
    fn missing_or_broken_file_gives_defaults() {
        let f = temp("missing");
        let s = Settings::at(f.clone());
        assert!(!s.bool("show_hidden", false));
        assert_eq!(s.strings("session_tabs"), Vec::<String>::new());
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "{ not json").unwrap();
        assert_eq!(Settings::at(f.clone()).int("session_current", 3), 3);
        std::fs::write(&f, "\u{feff}{\"show_hidden\": true, \"session_current\": \"x\"}").unwrap();
        let s = Settings::at(f.clone());
        assert!(s.bool("show_hidden", false));
        assert_eq!(s.int("session_current", 0), 0); // the wrong type counts as missing
        let _ = std::fs::remove_dir_all(f.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn saves_only_what_changed() {
        let f = temp("merge");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, r#"{"theme": "dark", "session_tabs": ["C:\\a"], "bookmarks": ["D:\\x"]}"#).unwrap();
        let mut s = Settings::at(f.clone());
        assert_eq!(s.strings("session_tabs"), ["C:\\a"]);
        assert!(s.set("session_tabs", vec!["C:\\b".to_string(), "C:\\c".to_string()]));
        assert!(!s.set("theme", "dark")); // unchanged
        // meanwhile another Burrow changed something else in the file
        std::fs::write(&f, r#"{"theme": "light", "session_tabs": ["C:\\a"], "bookmarks": ["D:\\x"]}"#).unwrap();
        s.save().unwrap();
        let again = Settings::at(f.clone());
        assert_eq!(again.strings("session_tabs"), ["C:\\b", "C:\\c"]);
        assert_eq!(again.string("theme"), "light"); // theirs, kept
        assert_eq!(again.strings("bookmarks"), ["D:\\x"]);
        assert!(!f.with_extension("tmp").exists());
        let _ = std::fs::remove_dir_all(f.parent().unwrap().parent().unwrap());
    }
}
