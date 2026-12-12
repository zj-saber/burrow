//! The slow log: when opening a folder takes a while, or the window stops answering, a line
//! goes to %APPDATA%\Burrow\slow.log saying how long each step took (reading the disk, its
//! free space, icons and name widths, waiting for the window, showing the rows). A sleeping
//! USB disk and Burrow's own work look different there, so a slow drive can be told apart
//! from a slow Burrow. Nothing is written while things are quick. The file starts again once
//! it passes 256 KB.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const MAX: u64 = 256 * 1024;
/// an open slower than this is written down (the tests set BURROW_SLOW_MS to see a line)
pub static SLOW_OPEN: LazyLock<Duration> =
    LazyLock::new(|| Duration::from_millis(std::env::var("BURROW_SLOW_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(700)));
/// the window not answering for this long is written down
const FROZEN: Duration = Duration::from_millis(1000);

fn file() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home())).join("Burrow").join("slow.log")
}

fn now_text() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    crate::shell::local_time_as(now, "%Y-%m-%d %H:%M:%S")
}

/// Adds a line to the log (on whatever thread calls it: it's one small append).
pub fn write(line: &str) {
    let path = file();
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
    let start_over = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX);
    let f = std::fs::OpenOptions::new().create(true).write(true).append(!start_over).truncate(start_over).open(&path);
    if let Ok(mut f) = f {
        let _ = writeln!(f, "{}  Burrow {}  {line}", now_text(), env!("BURROW_BUILD"));
    }
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

/// How long each step of opening a folder took.
#[derive(Debug, Default, Clone)]
pub struct Steps {
    /// asked (clicked, typed, Back…) until the reading thread began
    pub start: Duration,
    pub list: Duration,
    pub space: Duration,
    pub prepare: Duration,
    /// the answer waiting for the window's thread to take it
    pub queued: Duration,
    /// the rows made and shown
    pub show: Duration,
    pub items: usize,
}

impl Steps {
    pub fn total(&self) -> Duration {
        self.start + self.list + self.space + self.prepare + self.queued + self.show
    }

    pub fn line(&self, path: &str) -> String {
        format!(
            "opened {path} in {} ms ({} items): starting {} ms, reading the disk {} ms, free space {} ms, icons and names {} ms, waiting for the window {} ms, showing {} ms",
            ms(self.total()),
            self.items,
            ms(self.start),
            ms(self.list),
            ms(self.space),
            ms(self.prepare),
            ms(self.queued),
            ms(self.show)
        )
    }
}

/// What the window was doing, for a freeze's line.
static DOING: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));
static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);
/// when the window last answered (ms since STARTED)
static ANSWERED: AtomicU64 = AtomicU64::new(0);

fn since_start() -> u64 {
    STARTED.elapsed().as_millis() as u64
}

pub fn doing(what: &str) {
    if let Ok(mut d) = DOING.lock() {
        what.clone_into(&mut d);
    }
}

/// Starts the freeze watch: a thread asks the window to answer every quarter second, and
/// writes down any time it took longer than a second (once it answers again).
pub fn watch_freezes() {
    ANSWERED.store(since_start(), Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("freezes".into()).spawn(|| {
        let mut stuck_since: Option<u64> = None;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let asked = since_start();
            if slint::invoke_from_event_loop(|| ANSWERED.store(since_start(), Ordering::Relaxed)).is_err() {
                return; // the window's loop has ended
            }
            let last = ANSWERED.load(Ordering::Relaxed);
            let behind = asked.saturating_sub(last);
            match stuck_since {
                None if behind as u128 > FROZEN.as_millis() => stuck_since = Some(last),
                Some(from) if last > from => {
                    let what = DOING.lock().map(|d| d.clone()).unwrap_or_default();
                    write(&format!("the window didn't answer for {} ms ({what})", last - from));
                    stuck_since = None;
                }
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line() {
        let s = Steps { list: Duration::from_millis(5200), show: Duration::from_millis(30), items: 444, ..Default::default() };
        let l = s.line(r"G:\music");
        assert!(l.starts_with(r"opened G:\music in 5230 ms (444 items)"), "{l}");
        assert!(l.contains("reading the disk 5200 ms") && l.contains("showing 30 ms"), "{l}");
    }
}
