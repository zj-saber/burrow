//! The crash log. If Burrow ever fails (a Rust panic, on any thread), what happened is added to
//! %APPDATA%\Burrow\crash.log: when, which build, the message and where in the code. Nothing
//! runs until then. The file is started again once it passes 256 KB, so it never grows.
//! Tests make a crash on purpose with BURROW_CRASH_TEST.

use std::io::Write;
use std::path::PathBuf;

const MAX: u64 = 256 * 1024;

fn file() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home())).join("Burrow").join("crash.log")
}

/// One entry of the log.
fn entry(when: &str, thread: &str, message: &str, place: &str) -> String {
    format!("{when}  Burrow {}  thread {thread}\n  {message}\n  at {place}\n\n", env!("BURROW_BUILD"))
}

/// At the very start: from now on a crash is written down (and then goes on as before).
pub fn watch() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".into());
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let thread = std::thread::current().name().unwrap_or("(unnamed)").to_string();
        let text = entry(&crate::shell::local_time_as(now, "%Y-%m-%d %H:%M:%S"), &thread, &message, &place);
        let path = file();
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        let start_over = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX);
        let f = std::fs::OpenOptions::new().create(true).write(true).append(!start_over).truncate(start_over).open(&path);
        if let Ok(mut f) = f {
            let _ = f.write_all(text.as_bytes());
        }
        before(info);
    }));
}

/// For the tests: a crash a moment after the window shows, when BURROW_CRASH_TEST is set. It's
/// written down like any other, then caught, so Burrow stays open (and Windows shows nothing).
pub fn test_crash() {
    if std::env::var_os("BURROW_CRASH_TEST").is_some() {
        crate::files::later(|| {
            let _ = std::panic::catch_unwind(|| panic!("a crash on purpose (BURROW_CRASH_TEST)"));
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_entry() {
        let e = super::entry("2026-12-10 09:00:00", "main", "boom", "src\\main.rs:12");
        assert!(e.starts_with("2026-12-10 09:00:00  Burrow ") && e.contains("\n  boom\n  at src\\main.rs:12\n"));
    }
}
