//! Nightly updates. A look at GitHub's releases (a few seconds after the start when
//! `check_updates` is on, and from Tools ▸ Check for updates): a nightly newer than this build
//! puts an Update button by the menu. Clicking it downloads that nightly's zip (only from this
//! repository's release downloads, checked against the SHA-256 GitHub lists for it), unpacks it
//! with Windows' own tar, swaps Burrow.exe in place (the running one becomes Burrow.exe.old,
//! removed at the next start) and starts the new one, which opens your tabs again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::{shell, with, MainWindow, State};

const FEED: &str = "https://api.github.com/repos/zj-saber/burrow/releases?per_page=20";
const DOWNLOADS: &str = "https://github.com/zj-saber/burrow/releases/download/";
/// the start's look waits this long, so it never competes with the first folder
const CHECK_AFTER: Duration = Duration::from_secs(4);

/// This build's commit and its time (seconds since 1970), from build.rs ("" outside git).
const COMMIT: &str = env!("BURROW_COMMIT");
const COMMIT_TIME: &str = env!("BURROW_COMMIT_TIME");

static RESTART: AtomicBool = AtomicBool::new(false);

/// A newer nightly: its tag and its zip.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub tag: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Default)]
pub struct Update {
    found: Option<Found>,
    busy: bool,
}

/// Tests point the app at a file of their own instead of GitHub (BURROW_UPDATE_FEED).
fn test_feed() -> Option<String> {
    std::env::var("BURROW_UPDATE_FEED").ok().filter(|f| !f.is_empty())
}

/// Seconds since 1970 of GitHub's "2026-12-08T20:30:00Z" (0 when it isn't one).
fn seconds(t: &str) -> i64 {
    let num = |a: usize, b: usize| t.get(a..b).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(h), Some(mi), Some(s)) = (num(0, 4), num(5, 7), num(8, 10), num(11, 13), num(14, 16), num(17, 19)) else {
        return 0;
    };
    // days from 1970-01-01 to that date (Howard Hinnant's days_from_civil)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + h * 3600 + mi * 60 + s
}

/// The newest nightly in GitHub's list of releases, if it's another build than this one
/// (`commit`) and came out after it (`built`).
pub fn newest(json: &str, commit: &str, built: i64, allow_files: bool) -> Option<Found> {
    let releases: Value = serde_json::from_str(json).ok()?;
    let r = releases
        .as_array()?
        .iter()
        .filter(|r| r["tag_name"].as_str().is_some_and(|t| t.starts_with("nightly-")) && !r["draft"].as_bool().unwrap_or(false))
        .max_by_key(|r| seconds(r["published_at"].as_str().unwrap_or("")))?;
    let target = r["target_commitish"].as_str().unwrap_or("");
    if commit.is_empty() || target.eq_ignore_ascii_case(commit) || seconds(r["published_at"].as_str()?) <= built {
        return None;
    }
    let zip = r["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.starts_with("Burrow-nightly-") && n.ends_with(".zip")))?;
    let url = zip["browser_download_url"].as_str()?;
    if !url.starts_with(DOWNLOADS) && !(allow_files && url.starts_with("file:")) {
        return None;
    }
    let sha256 = zip["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    Some(Found { tag: r["tag_name"].as_str()?.to_string(), url: url.to_string(), sha256 })
}

/// A file from the web (or, for tests, a file: one) saved at `to`.
fn download(url: &str, to: &Path) -> Result<(), String> {
    if let Some(path) = url.strip_prefix("file:///").or_else(|| url.strip_prefix("file:")) {
        return std::fs::copy(path.replace('/', "\\"), to).map(|_| ()).map_err(|e| e.to_string());
    }
    use windows_sys::Win32::System::Com::Urlmon::URLDownloadToFileW;
    let r = unsafe { URLDownloadToFileW(std::ptr::null_mut(), shell::wide(url).as_ptr(), shell::wide(&to.to_string_lossy()).as_ptr(), 0, std::ptr::null_mut()) };
    if r == 0 { Ok(()) } else { Err(format!("the download failed (error {:#x})", r as u32)) }
}

fn sha256(data: &[u8]) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    out.iter().map(|b| format!("{b:02x}")).collect()
}

fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("burrow-update-{}", std::process::id()))
}

/// What the last update left: the old Burrow.exe and the unpacked download.
fn clean() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(format!("{}.old", exe.display()));
    }
    if let Ok(dir) = std::fs::read_dir(std::env::temp_dir()) {
        for e in dir.flatten() {
            if e.file_name().to_string_lossy().starts_with("burrow-update-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// At the start: tidies up after an update, then (if `check_updates` is on) looks for a newer
/// nightly after a few seconds.
pub fn start(s: &State) {
    let look = s.settings.bool("check_updates", true);
    std::thread::spawn(move || {
        clean();
        if look {
            std::thread::sleep(CHECK_AFTER);
            look_now(false);
        }
    });
}

/// Tools ▸ Check for updates (or Update to … once one is found).
pub fn chosen() {
    let found = with(|s, _| s.update.found.is_some());
    if found {
        install();
    } else {
        with(|s, ui| crate::message(s, ui, "Looking for a newer nightly…".into()));
        std::thread::spawn(|| look_now(true));
    }
}

/// Asks GitHub (on this thread: it waits on the network).
fn look_now(told: bool) {
    shell::init_com();
    let feed = match test_feed() {
        Some(f) => std::fs::read_to_string(f).map_err(|e| e.to_string()),
        None => {
            // a new address each time, so Windows' web cache never answers instead
            let file = std::env::temp_dir().join(format!("burrow-feed-{}.json", std::process::id()));
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let got = download(&format!("{FEED}&t={stamp}"), &file).and_then(|_| std::fs::read_to_string(&file).map_err(|e| e.to_string()));
            let _ = std::fs::remove_file(&file);
            got
        }
    };
    let found = feed.as_ref().ok().and_then(|f| newest(f, COMMIT, COMMIT_TIME.parse().unwrap_or(0), test_feed().is_some()));
    let _ = slint::invoke_from_event_loop(move || {
        with(|s, ui| {
            ui.set_update_tag(found.as_ref().map(|f| f.tag.as_str()).unwrap_or("").into());
            s.update.found = found.clone();
            if told {
                let text = match (&found, &feed) {
                    (Some(f), _) => format!("{} is out: click Update to install it", f.tag),
                    (None, Ok(_)) => "This is the newest nightly".into(),
                    (None, Err(e)) => format!("Couldn't look for updates: {e}"),
                };
                crate::message(s, ui, text);
            }
            crate::probe(s, ui);
        })
    });
}

/// The Update button: download, check, unpack, swap, start the new one.
pub fn install() {
    let Some(found) = with(|s, ui| {
        if s.update.busy {
            return None;
        }
        let f = s.update.found.clone()?;
        s.update.busy = true;
        ui.set_update_busy(true);
        crate::message(s, ui, format!("Downloading {}…", f.tag));
        Some(f)
    }) else {
        return;
    };
    std::thread::spawn(move || {
        shell::init_com();
        let got = fetch(&found);
        let _ = slint::invoke_from_event_loop(move || {
            let done = match got {
                Ok(new_exe) => swap(&new_exe),
                Err(e) => Err(e),
            };
            with(|s, ui| {
                s.update.busy = false;
                ui.set_update_busy(false);
                match done {
                    Ok(()) => {
                        RESTART.store(true, Ordering::SeqCst);
                        crate::remember_window(s, ui);
                        let _ = slint::quit_event_loop();
                    }
                    Err(e) => crate::message(s, ui, format!("Couldn't update: {e}")),
                }
                crate::probe(s, ui);
            });
        });
    });
}

/// The zip downloaded, checked and unpacked: the new Burrow.exe's path.
fn fetch(f: &Found) -> Result<PathBuf, String> {
    let dir = work_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join("nightly.zip");
    download(&f.url, &zip)?;
    let data = std::fs::read(&zip).map_err(|e| e.to_string())?;
    if sha256(&data) != f.sha256 {
        return Err("the download doesn't match the release (SHA-256)".into());
    }
    let tar = std::env::var("SystemRoot").map(|r| format!("{r}\\System32\\tar.exe")).unwrap_or_else(|_| "tar.exe".into());
    use std::os::windows::process::CommandExt;
    let ok = std::process::Command::new(tar).arg("-xf").arg(&zip).arg("-C").arg(&dir).creation_flags(0x0800_0000).status(); // CREATE_NO_WINDOW
    if !ok.is_ok_and(|s| s.success()) {
        return Err("the zip couldn't be unpacked".into());
    }
    let exe = dir.join("Burrow").join("Burrow.exe");
    if exe.is_file() { Ok(exe) } else { Err("there's no Burrow.exe in the zip".into()) }
}

/// The running Burrow.exe makes way (Windows lets a running program be renamed) for the new one.
fn swap(new_exe: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = PathBuf::from(format!("{}.old", exe.display()));
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("Burrow.exe can't be replaced here ({e})"))?;
    if let Err(e) = std::fs::copy(new_exe, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("the new Burrow.exe couldn't be put in place ({e})"));
    }
    Ok(())
}

/// After the window closed for an update: the new Burrow starts (and reopens the tabs).
pub fn restart_if_asked() {
    if RESTART.load(Ordering::SeqCst) {
        if let Ok(exe) = std::env::current_exe() {
            // the old Burrow may still be listening for later starts as it ends
            let _ = std::process::Command::new(exe).env(crate::instance::NO_HANDOFF, "1").spawn();
        }
    }
}

/// Tools' last entry.
pub fn menu_label(s: &State) -> String {
    match &s.update.found {
        Some(f) => format!("Update to {}", f.tag),
        None => "Check for updates".into(),
    }
}

/// For the probe.
pub fn probe_lines(ui: &MainWindow) -> String {
    format!("update={}\nupdate_busy={}\n", ui.get_update_tag(), ui.get_update_busy() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(target: &str, published: &str, url: &str) -> String {
        format!(
            r#"[{{"tag_name":"v0.13.29","prerelease":false,"target_commitish":"main","published_at":"2027-01-01T00:00:00Z","assets":[]}},
               {{"tag_name":"nightly-2026-12-09","prerelease":true,"target_commitish":"{target}","published_at":"{published}",
                 "assets":[{{"name":"Burrow-nightly-2026-12-09-windows-x64.zip","browser_download_url":"{url}","digest":"sha256:ABCD"}}]}},
               {{"tag_name":"nightly-2026-12-08","prerelease":true,"target_commitish":"old","published_at":"2026-12-08T10:00:00Z","assets":[]}}]"#
        )
    }

    #[test]
    fn dates() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), 0);
        assert_eq!(seconds("2026-12-08T20:30:05Z"), 1_796_761_805);
        assert_eq!(seconds("2000-02-29T12:00:00Z"), 951_825_600);
        assert_eq!(seconds("soon"), 0);
    }

    #[test]
    fn a_newer_nightly() {
        let url = "https://github.com/zj-saber/burrow/releases/download/nightly-2026-12-09/Burrow-nightly-2026-12-09-windows-x64.zip";
        let built = seconds("2026-12-08T12:00:00Z");
        let f = newest(&feed("abc123", "2026-12-09T08:00:00Z", url), "def456", built, false).unwrap();
        assert_eq!((f.tag.as_str(), f.url.as_str(), f.sha256.as_str()), ("nightly-2026-12-09", url, "abcd"));
        // the same build, an older one, no commit known, a zip from anywhere else: nothing
        assert_eq!(newest(&feed("def456", "2026-12-09T08:00:00Z", url), "def456", built, false), None);
        assert_eq!(newest(&feed("abc123", "2026-12-08T11:00:00Z", url), "def456", built, false), None);
        assert_eq!(newest(&feed("abc123", "2026-12-09T08:00:00Z", url), "", built, false), None);
        assert_eq!(newest(&feed("abc123", "2026-12-09T08:00:00Z", "https://example.com/x.zip"), "def456", built, false), None);
        assert_eq!(newest("not json", "def456", built, false), None);
    }

    #[test]
    fn hashes() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
