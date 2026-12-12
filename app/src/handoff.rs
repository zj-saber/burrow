//! Coming from the Python Burrow. Its updater installs this build the way it installs its own:
//! the zip's files copied over its folder (%LOCALAPPDATA%\Programs\Burrow), Burrow.exe
//! replaced, nothing removed. So at the start (on the update thread, never in the way) this
//! build removes what only the Python app used, its `_internal` folder (~100 MB), but only
//! when that folder is plainly the Python app's (base_library.zip and python3*.dll in it),
//! and keeps Settings ▸ Apps' entry (install.ps1's) up to date: version and size. The
//! uninstaller (uninstall.ps1) and the shortcuts point at the folder and Burrow.exe, so they
//! go on working. Settings were always shared (%APPDATA%\Burrow). The setup
//! (installer\burrow.iss) installs to the same folder with an entry of its own, kept up to date
//! the same way.

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

/// install.ps1's entry, and the setup's (Inno Setup names it after its AppId)
const APPS_KEYS: [&str; 2] = [
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Burrow",
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Burrow_is1",
];

/// What the start found: 1 the Python app's files removed, 2 Settings ▸ Apps brought up to
/// date (both: 3). For the probe.
static DONE: AtomicU8 = AtomicU8::new(0);
/// What each Settings ▸ Apps key looked like at the start, for the probe (why an entry wasn't updated).
static WHY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Is this `_internal` (next to Burrow.exe) the Python Burrow's?
fn pythons(internal: &Path) -> bool {
    internal.join("base_library.zip").is_file()
        && std::fs::read_dir(internal).is_ok_and(|d| {
            d.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.starts_with("python3") && n.ends_with(".dll")
            })
        })
}

fn same_folder(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(&b.to_string_lossy())
}

/// At the start, on a thread of its own.
pub fn tidy() {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    let mut done = 0;
    let internal = dir.join("_internal");
    if pythons(&internal) && std::fs::remove_dir_all(&internal).is_ok() {
        done |= 1;
    }
    let mut why = Vec::new();
    if let Some(b) = crate::integration::Base::open() {
        for key in APPS_KEYS {
            let loc = b.get(key, "InstallLocation");
            why.push(format!("{}:{}", key.rsplit('\\').next().unwrap_or(key), match &loc {
                None => "none".to_string(),
                Some(l) if same_folder(l, &dir) => "here".to_string(),
                Some(l) => format!("elsewhere({l} vs {})", dir.display()),
            }));
            if loc.is_some_and(|loc| same_folder(&loc, &dir)) {
                let version = env!("BURROW_VERSION");
                if b.get(key, "DisplayVersion").as_deref() != Some(version) || done & 1 != 0 {
                    if let Err(e) = b.set(key, "DisplayVersion", version) {
                        why.push(e);
                    }
                    let kb = std::fs::read_dir(&dir).map(|d| d.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum::<u64>() / 1024).unwrap_or(0);
                    let _ = b.set_dword(key, "EstimatedSize", kb as u32);
                    done |= 2;
                }
            }
        }
    } else {
        why.push("no registry".into());
    }
    *WHY.lock().unwrap() = why.join(" ");
    DONE.store(done, Ordering::SeqCst);
}

pub fn probe_lines() -> String {
    format!("handoff={}\nhandoff_why={}\n", DONE.load(Ordering::SeqCst), WHY.lock().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pythons() {
        let d = std::env::temp_dir().join(format!("burrow-handoff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(!pythons(&d));
        std::fs::write(d.join("base_library.zip"), b"").unwrap();
        assert!(!pythons(&d));
        std::fs::write(d.join("python314.dll"), b"").unwrap();
        assert!(pythons(&d));
        let _ = std::fs::remove_dir_all(&d);
        assert!(same_folder(r"C:\Users\x\AppData\Local\Programs\Burrow\", Path::new(r"c:\users\x\appdata\local\programs\burrow")));
        assert!(!same_folder(r"C:\Burrow2", Path::new(r"C:\Burrow")));
    }
}
