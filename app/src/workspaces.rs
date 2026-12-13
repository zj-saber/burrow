//! Saved workspaces: a window's tabs (and split panes) kept under a name (Go ▸ Save workspace),
//! opened again later in a window of their own (Go ▸ the workspace's name), exactly as the
//! session is restored at start. The name comes from the tabs' folders. A window showing a
//! saved workspace offers Forget instead of Save. Kept in %APPDATA%\Burrow\workspaces.json;
//! read only when a menu or the palette is opened.

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::State;

/// `--workspace=<name>`: a window opened on a workspace.
pub const ARG: &str = "--workspace=";

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub name: String,
    /// the left or top pane's tabs (or the only pane's) and its showing tab
    pub tabs: Vec<String>,
    pub cur: usize,
    /// the panes, as in the `pane_layout` setting (null with one pane)
    pub layout: Value,
}

fn file() -> PathBuf {
    let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home()));
    dir.join("Burrow").join("workspaces.json")
}

pub fn parse(text: &str) -> Vec<Workspace> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return vec![] };
    let Some(items) = v.get("items").and_then(Value::as_array) else { return vec![] };
    items
        .iter()
        .filter_map(|w| {
            let tabs: Vec<String> = w.get("tabs")?.as_array()?.iter().filter_map(|t| t.as_str().map(String::from)).collect();
            Some(Workspace {
                name: w.get("name")?.as_str()?.to_string(),
                cur: (w.get("cur").and_then(Value::as_u64).unwrap_or(0) as usize).min(tabs.len().saturating_sub(1)),
                tabs,
                layout: w.get("layout").cloned().unwrap_or(Value::Null),
            })
        })
        .filter(|w| !w.tabs.is_empty() || !w.layout.is_null())
        .collect()
}

pub fn to_json(list: &[Workspace]) -> String {
    let items: Vec<Value> = list.iter().map(|w| json!({ "name": w.name, "tabs": w.tabs, "cur": w.cur, "layout": w.layout })).collect();
    serde_json::to_string_pretty(&json!({ "version": 1, "items": items })).unwrap_or_default()
}

pub fn all() -> Vec<Workspace> {
    std::fs::read_to_string(file()).map(|t| parse(&t)).unwrap_or_default()
}

fn store(list: &[Workspace]) -> bool {
    let path = file();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&path, to_json(list)).is_ok()
}

pub fn get(name: &str) -> Option<Workspace> {
    all().into_iter().find(|w| w.name == name)
}

/// "Downloads + Projects + 2 more": from the folders' names, made unlike the others'.
pub fn name_for(paths: &[String], taken: &[String]) -> String {
    let leaf = |p: &str| -> String {
        if crate::home::is_home(p) {
            return "Home".into();
        }
        let t = p.trim_end_matches('\\');
        let l = t.rsplit('\\').next().unwrap_or(t);
        if l.is_empty() { p.to_string() } else if l.ends_with(':') { format!("{l}\\") } else { l.to_string() }
    };
    let mut seen: Vec<String> = vec![];
    for p in paths {
        let l = leaf(p);
        if !seen.contains(&l) {
            seen.push(l);
        }
    }
    let mut base = seen.iter().take(3).cloned().collect::<Vec<_>>().join(" + ");
    if seen.len() > 3 {
        base += &format!(" + {} more", seen.len() - 3);
    }
    if base.is_empty() {
        base = "Workspace".into();
    }
    let mut name = base.clone();
    let mut n = 2;
    while taken.contains(&name) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// This window's tabs and panes, as a workspace would keep them (no name yet).
fn current(s: &State) -> Workspace {
    let (tabs, cur, layout) = crate::panes::session(s);
    Workspace { name: String::new(), tabs, cur, layout }
}

/// The saved workspace this window shows, if any (same tabs and panes; which tab shows
/// doesn't matter).
pub fn showing(s: &State) -> Option<String> {
    let now = current(s);
    let strip = |l: &Value| -> Value {
        let mut l = l.clone();
        if let Some(c) = l.get_mut("c").and_then(Value::as_array_mut) {
            for p in c {
                if let Some(o) = p.as_object_mut() {
                    o.remove("cur");
                }
            }
        }
        l
    };
    all().into_iter().find(|w| w.tabs == now.tabs && strip(&w.layout) == strip(&now.layout)).map(|w| w.name)
}

/// Go ▸ Save workspace: this window's tabs and panes, under a name made from them.
pub fn save(s: &State) -> Option<String> {
    let mut list = all();
    let mut w = current(s);
    if w.tabs.iter().all(|p| p.is_empty()) {
        return None;
    }
    let mut paths = w.tabs.clone();
    if let Some(c) = w.layout.get("c").and_then(Value::as_array) {
        for p in c {
            paths.extend(p.get("tabs").and_then(Value::as_array).into_iter().flatten().filter_map(|t| t.as_str().map(String::from)));
        }
    }
    let taken: Vec<String> = list.iter().map(|w| w.name.clone()).collect();
    w.name = name_for(&paths, &taken);
    let name = w.name.clone();
    list.push(w);
    store(&list).then_some(name)
}

pub fn forget(name: &str) -> bool {
    let mut list = all();
    let before = list.len();
    list.retain(|w| w.name != name);
    list.len() != before && store(&list)
}

/// Go menu's entries: Save (or Forget) and each workspace.
pub fn menu_items(s: &State) -> Vec<crate::MenuItem> {
    use crate::menu::{item, sep};
    let list = all();
    let mut v = vec![sep()];
    match showing(s) {
        Some(name) => v.push(item(&format!("ws_forget:{name}"), &format!("Forget workspace \u{201c}{name}\u{201d}"), "")),
        None => v.push(item("ws_save", "Save workspace", "")),
    }
    for w in &list {
        v.push(item(&format!("ws_open:{}", w.name), &format!("Workspace: {}", w.name), ""));
    }
    v
}

/// For the probe: the saved workspaces, and the one this window shows.
pub fn probe_lines(s: &State) -> String {
    format!("workspaces={}
workspace_showing={}
", all().iter().map(|w| w.name.as_str()).collect::<Vec<_>>().join("|"), showing(s).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(name_for(&p(&[r"C:\Users\z\Downloads", r"D:\Projects\"]), &[]), "Downloads + Projects");
        assert_eq!(name_for(&p(&[r"C:\a", r"C:\b", r"C:\c", r"C:\d", r"C:\e"]), &[]), "a + b + c + 2 more");
        assert_eq!(name_for(&p(&[r"D:\", r"C:\x\a", r"E:\a"]), &[]), r"D:\ + a");
        assert_eq!(name_for(&p(&[r"C:\a"]), &["a".to_string(), "a (2)".to_string()]), "a (3)");
    }

    #[test]
    fn round_trip() {
        let list = vec![
            Workspace { name: "a + b".into(), tabs: vec![r"C:\a".into(), r"C:\b".into()], cur: 1, layout: Value::Null },
            Workspace { name: "x".into(), tabs: vec![r"C:\a".into()], cur: 0, layout: json!({"o": "h", "c": [{"tabs": [r"C:\a"], "cur": 0}, {"tabs": [r"D:\x"], "cur": 0}]}) },
        ];
        assert_eq!(parse(&to_json(&list)), list);
        assert!(parse("not json").is_empty());
        assert_eq!(parse(r#"{"items": [{"name": "n", "tabs": ["C:\\a"], "cur": 9}]}"#)[0].cur, 0);
    }
}
