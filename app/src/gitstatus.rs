//! Git status: inside a Git working tree the status bar names the branch (read from .git's
//! HEAD, no program run), and the Git column (off unless added from the header's menu) shows
//! each file's state (Modified, New, Added, Deleted, Renamed, Conflict) and "Changes" on a
//! folder with changes inside, from `git status`, run on a thread only while that column is
//! shown. Local drives only: a network share or a virtual place is never looked at.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
struct Info {
    folder: String,
    /// the working tree's top folder and branch ("" outside one)
    root: String,
    branch: String,
    /// lower-case name in this folder → its state; None until `git status` has run
    marks: Option<HashMap<String, &'static str>>,
    changed: usize,
    at: Option<Instant>,
    asking: bool,
}

thread_local! {
    static NOW: RefCell<Info> = RefCell::new(Info::default());
}

/// Called whenever the list is shown: looks again (on a thread) when the folder changed, or
/// its status is wanted and more than two seconds old.
pub fn ensure(folder: &str, want_status: bool) {
    if folder.is_empty() || folder.starts_with("::") || folder.starts_with(r"\\") {
        NOW.with_borrow_mut(|n| *n = Info { folder: folder.to_string(), ..Info::default() });
        return;
    }
    let go = NOW.with_borrow_mut(|n| {
        let same = n.folder.eq_ignore_ascii_case(folder);
        let fresh = n.at.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        let need = !same || (want_status && !n.root.is_empty() && (n.marks.is_none() || !fresh));
        if !need || (same && n.asking) {
            return false;
        }
        if !same {
            *n = Info { folder: folder.to_string(), ..Info::default() };
        }
        n.asking = true;
        true
    });
    if !go {
        return;
    }
    let folder = folder.to_string();
    std::thread::spawn(move || {
        let (root, branch) = find_repo(&folder).unwrap_or_default();
        let marks = (want_status && !root.is_empty()).then(|| status(&root, &folder)).flatten();
        let _ = slint::invoke_from_event_loop(move || arrived(folder, root, branch, marks));
    });
}

fn arrived(folder: String, root: String, branch: String, marks: Option<HashMap<String, &'static str>>) {
    let ok = NOW.with_borrow_mut(|n| {
        if !n.folder.eq_ignore_ascii_case(&folder) {
            return false;
        }
        n.asking = false;
        n.changed = marks.as_ref().map_or(0, |m| m.len());
        if marks.is_some() {
            n.marks = marks;
        }
        n.root = root;
        n.branch = branch;
        n.at = Some(Instant::now());
        true
    });
    if ok {
        crate::with(|s, ui| {
            if s.folder.eq_ignore_ascii_case(&folder) {
                s.rows.redraw_all();
                crate::update_status(s, ui);
                crate::probe(s, ui);
            }
        });
    }
}

/// A row's text in the Git column.
pub fn mark(name: &str) -> &'static str {
    NOW.with_borrow(|n| n.marks.as_ref().and_then(|m| m.get(&name.to_lowercase()).copied()).unwrap_or(""))
}

/// For the status bar: "main · 3 changed" inside a working tree.
pub fn summary(folder: &str) -> Option<String> {
    NOW.with_borrow(|n| {
        if n.branch.is_empty() || !n.folder.eq_ignore_ascii_case(folder) {
            return None;
        }
        Some(match &n.marks {
            Some(_) if n.changed > 0 => format!("git {} · {} changed", n.branch, n.changed),
            _ => format!("git {}", n.branch),
        })
    })
}

pub fn probe_lines() -> String {
    NOW.with_borrow(|n| {
        let marks = n.marks.as_ref().map(|m| {
            let mut v: Vec<String> = m.iter().map(|(k, s)| format!("{k}={s}")).collect();
            v.sort();
            v.join("|")
        });
        format!("git_branch={}\ngit_marks={}\n", n.branch, marks.unwrap_or_default())
    })
}

// ----- the working tree

/// The working tree `folder` is in: its top folder, and the branch (or a short commit id
/// when detached).
fn find_repo(folder: &str) -> Option<(String, String)> {
    let mut dir = PathBuf::from(folder);
    loop {
        let dot = dir.join(".git");
        if let Ok(m) = std::fs::metadata(&dot) {
            let gitdir = if m.is_dir() {
                dot
            } else {
                // a worktree or submodule: "gitdir: <path>"
                let t = std::fs::read_to_string(&dot).ok()?;
                let p = PathBuf::from(t.trim().strip_prefix("gitdir:")?.trim());
                if p.is_absolute() { p } else { dir.join(p) }
            };
            let head = std::fs::read_to_string(gitdir.join("HEAD")).ok()?;
            return Some((dir.to_string_lossy().trim_end_matches('\\').to_string(), branch_of(&head)));
        }
        if !dir.pop() {
            return None;
        }
    }
}

pub fn branch_of(head: &str) -> String {
    let h = head.trim();
    match h.strip_prefix("ref:") {
        Some(r) => r.trim().strip_prefix("refs/heads/").unwrap_or(r.trim()).to_string(),
        None => h.chars().take(7).collect(),
    }
}

fn git_exe() -> Option<PathBuf> {
    static EXE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    EXE.get_or_init(|| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .map(|d| d.join("git.exe"))
            .chain([r"C:\Program Files\Git\cmd\git.exe", r"C:\Program Files (x86)\Git\cmd\git.exe"].map(PathBuf::from))
            .chain(std::env::var_os("LOCALAPPDATA").map(|l| Path::new(&l).join(r"Programs\Git\cmd\git.exe")))
            .find(|p| p.is_file())
    })
    .clone()
}

/// `git status` for `folder` (in the tree at `root`): each name here with its state.
fn status(root: &str, folder: &str) -> Option<HashMap<String, &'static str>> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let exe = git_exe()?;
    let mut child = Command::new(exe)
        .args(["-c", "core.quotepath=off", "status", "--porcelain=v1", "-z", "--untracked-files=normal", "--ignore-submodules=dirty", "--", "."])
        .current_dir(folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .ok()?;
    // a huge tree: given up on after 10 s
    let out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut v = vec![];
        let _ = std::io::Read::read_to_end(&mut std::io::BufReader::new(out), &mut v);
        v
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(10) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => return None,
        }
    }
    let bytes = reader.join().ok()?;
    let rel = folder.get(root.len()..).unwrap_or("").trim_matches('\\').replace('\\', "/");
    Some(parse(&String::from_utf8_lossy(&bytes), &rel))
}

/// `git status --porcelain -z` read for the folder `rel` (from the tree's top, with "/").
pub fn parse(out: &str, rel: &str) -> HashMap<String, &'static str> {
    let prefix = if rel.is_empty() { String::new() } else { format!("{}/", rel.to_lowercase()) };
    let mut marks = HashMap::new();
    let mut parts = out.split('\0');
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let (xy, path) = entry.split_at(3);
        let xy = &xy[..2];
        if xy.starts_with('R') || xy.starts_with('C') {
            parts.next(); // the old name
        }
        let lower = path.to_lowercase();
        let Some(rest) = lower.strip_prefix(&prefix) else { continue };
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() {
            continue;
        }
        match rest.split_once('/') {
            Some((dir, _)) => {
                marks.insert(dir.to_string(), "Changes");
            }
            None => {
                // an untracked folder is listed as "dir/": a folder row
                let state = if path.ends_with('/') { if xy == "??" { "New" } else { "Changes" } } else { state_of(xy) };
                marks.entry(rest.to_string()).or_insert(state);
            }
        }
    }
    marks
}

fn state_of(xy: &str) -> &'static str {
    let (x, y) = (xy.chars().next().unwrap_or(' '), xy.chars().nth(1).unwrap_or(' '));
    match (x, y) {
        ('?', '?') => "New",
        ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => "Conflict",
        ('R', _) => "Renamed",
        ('A', _) => "Added",
        ('D', _) | (_, 'D') => "Deleted",
        _ => "Modified",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_status() {
        let out = " M app/src/main.rs\0?? app/new.txt\0R  app/b.rs\0app/a.rs\0A  app/ui/x.slint\0MM README.md\0?? app/fresh/\0UU app/conflict.rs\0 D app/gone.txt\0";
        let m = parse(out, "app");
        assert_eq!(m.get("src"), Some(&"Changes"));
        assert_eq!(m.get("ui"), Some(&"Changes"));
        assert_eq!(m.get("new.txt"), Some(&"New"));
        assert_eq!(m.get("b.rs"), Some(&"Renamed"));
        assert_eq!(m.get("a.rs"), None);
        assert_eq!(m.get("fresh"), Some(&"New"));
        assert_eq!(m.get("conflict.rs"), Some(&"Conflict"));
        assert_eq!(m.get("gone.txt"), Some(&"Deleted"));
        assert_eq!(m.get("readme.md"), None);
        let top = parse(out, "");
        assert_eq!(top.get("app"), Some(&"Changes"));
        assert_eq!(top.get("readme.md"), Some(&"Modified"));
    }

    #[test]
    fn branches() {
        assert_eq!(branch_of("ref: refs/heads/main\n"), "main");
        assert_eq!(branch_of("ref: refs/heads/feature/x"), "feature/x");
        assert_eq!(branch_of("0123456789abcdef\n"), "0123456");
    }
}
