//! Bookmarks mirrored in Explorer's Quick Access (Settings: quick_access_sync, on as in the
//! Python app): every bookmark pinned there, in the bookmarks' order; a bookmark taken away is
//! unpinned. Other pins are never touched.
//!
//! Nothing of it runs while you work: it's Explorer's own pin/unpin verbs, run by a hidden
//! PowerShell on a thread of its own, only after the bookmarks change (a second later, once
//! for a burst of changes) or, at start, only if they changed since the last time it ran.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{with, State};

const QUICK_ACCESS: &str = "shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}";
/// Tests: what would be run goes to this file instead (your Quick Access is never touched).
pub const TEST_LOG: &str = "BURROW_QA_LOG";

thread_local! {
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// bookmarks taken away since the last run: they're unpinned
    static REMOVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn on(s: &State) -> bool {
    s.settings.bool("quick_access_sync", true) && !crate::LITE
}

/// The bookmarks to pin: folders only (not Home or a tag's list).
fn wanted(s: &State) -> Vec<String> {
    crate::sidebar::bookmarks(s).into_iter().map(|(_, p)| p).filter(|p| !p.starts_with("::")).collect()
}

/// What was last mirrored, so a start with nothing new does nothing.
fn stamp(paths: &[String]) -> String {
    paths.iter().map(|p| p.to_lowercase()).collect::<Vec<_>>().join("|")
}

/// The bookmarks changed (`removed`: one taken away): mirrored a second from now.
pub fn changed(s: &State, removed: Option<String>) {
    if !on(s) {
        return;
    }
    if let Some(r) = removed.filter(|r| !r.starts_with("::")) {
        REMOVED.with_borrow_mut(|v| v.push(r));
    }
    soon(Duration::from_millis(1200));
}

/// At start: mirrored only if the bookmarks changed since the last run (a few seconds in, so
/// it never competes with the window coming up).
pub fn at_start(s: &State) {
    if on(s) && stamp(&wanted(s)) != s.settings.string("quick_access_synced") {
        soon(Duration::from_secs(8));
    }
}

/// The switch was turned on: everything pinned now.
pub fn switched_on() {
    soon(Duration::from_millis(200));
}

fn soon(after: Duration) {
    TIMER.with_borrow_mut(|t| {
        let t = t.get_or_insert_with(slint::Timer::default);
        t.start(slint::TimerMode::SingleShot, after, run);
    });
}

fn run() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        soon(Duration::from_secs(2)); // one at a time: again once this one's done
        return;
    }
    let Some(paths) = with(|s, _| on(s).then(|| wanted(s))) else {
        RUNNING.store(false, Ordering::SeqCst);
        return;
    };
    let removed = REMOVED.with_borrow_mut(std::mem::take);
    std::thread::spawn(move || {
        for r in &removed {
            ps(&format!("unpin {r}"), &unpin_script(r));
        }
        if !paths.is_empty() {
            let base = sync_script(&paths);
            let list = paths.join("|");
            // Explorer won't pin a folder again in the run that just unpinned it: two runs
            ps(&format!("order {list}"), &base.replace("ORDER", "$true").replace("PIN", "$false"));
            ps(&format!("pin {list}"), &base.replace("ORDER", "$false").replace("PIN", "$true"));
        }
        let done = stamp(&paths);
        let _ = slint::invoke_from_event_loop(move || {
            RUNNING.store(false, Ordering::SeqCst);
            with(|s, ui| {
                s.settings.set("quick_access_synced", done.as_str());
                crate::save_soon(s);
                crate::probe(s, ui);
            });
        });
    });
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn unpin_script(path: &str) -> String {
    format!(
        "$qa=(New-Object -ComObject Shell.Application).Namespace('{QUICK_ACCESS}'); $qa.Items() | Where-Object {{ $_.Path -eq {} }} | ForEach-Object {{ $_.InvokeVerb('unpinfromhome') }}",
        quote(path)
    )
}

/// The Python app's script: every folder pinned, and with ORDER in this order (from the first
/// out of place, those pins come off and go back in order: Explorer adds pins at the end).
fn sync_script(paths: &[String]) -> String {
    const SCRIPT: &str = r"
$sh = New-Object -ComObject Shell.Application
$qa = $sh.Namespace('QA_PATH')
function Key($p) { $p.TrimEnd([char]92).ToLower() }
function Pinned { @($qa.Items() | Where-Object { $_.ExtendedProperty('System.Home.IsPinned') } | ForEach-Object { Key $_.Path }) }
$want = @(WANTED | Where-Object { Test-Path -LiteralPath $_ })
$keys = @($want | ForEach-Object { Key $_ })
$pinned = Pinned
$have = @($pinned | Where-Object { $keys -contains $_ })
if (ORDER) {
  $i = 0
  while ($i -lt $have.Count -and $have[$i] -eq $keys[$i]) { $i++ }
  if ($i -lt $have.Count) {
    $redo = @($keys[$i..($keys.Count - 1)])
    for ($j = $i; $j -lt $keys.Count; $j++) {
      if ($pinned -contains $keys[$j]) {
        (New-Object -ComObject Shell.Application).Namespace('QA_PATH').Items() |
          Where-Object { (Key $_.Path) -eq $keys[$j] } | ForEach-Object { $_.InvokeVerb('unpinfromhome') }
        Start-Sleep -Milliseconds 150
      }
    }
    for ($t = 0; $t -lt 40; $t++) {
      $left = @(Pinned | Where-Object { $redo -contains $_ })
      if ($left.Count -eq 0) { break }
      Start-Sleep -Milliseconds 100
    }
  }
}
if (PIN) {
  $pinned = Pinned
  for ($j = 0; $j -lt $keys.Count; $j++) {
    if ($pinned -notcontains $keys[$j]) { $f = $sh.Namespace($want[$j]); if ($f) { $f.Self.InvokeVerb('pintohome') } }
  }
}
";
    SCRIPT.replace("QA_PATH", QUICK_ACCESS).replace("WANTED", &paths.iter().map(|p| quote(p)).collect::<Vec<_>>().join(","))
}

/// Runs a script in a hidden PowerShell (at most 20 s), at the lowest priority. (Tests: only
/// `what` is written down.)
fn ps(what: &str, script: &str) {
    if let Some(log) = std::env::var_os(TEST_LOG) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(f, "{what}");
        }
        return;
    }
    if std::env::var_os("BURROW_PROBE").is_some() {
        return; // a test without the log: never the real Quick Access
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
    let Ok(mut child) = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    for _ in 0..200 {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts() {
        let s = sync_script(&["C:\\It's".into(), "D:\\x".into()]);
        assert!(s.contains("$want = @('C:\\It''s','D:\\x' |"));
        assert!(s.contains(QUICK_ACCESS) && !s.contains("QA_PATH") && s.contains("if (ORDER)"));
        assert!(unpin_script("C:\\a").contains("$_.Path -eq 'C:\\a'"));
        assert_eq!(stamp(&["C:\\A".into(), "D:\\b".into()]), "c:\\a|d:\\b");
    }
}
