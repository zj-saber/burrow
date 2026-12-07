//! Adding up a folder: total bytes, files and folders inside it, at any depth, on a few
//! threads. Runs in the background; the totals so far can be read at any time (for a
//! running "so far" figure) until it's finished or cancelled.
//!
//! Counts what Explorer's Size counts: every file's length, hidden and system files
//! included; links and junctions aren't followed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::walk;

pub struct Sizing {
    cancel: AtomicBool,
    bytes: AtomicU64,
    files: AtomicU64,
    dirs: AtomicU64,
    finished: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub finished: bool,
}

impl Sizing {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn totals(&self) -> Totals {
        let finished = self.finished.load(Ordering::Acquire);
        Totals {
            bytes: self.bytes.load(Ordering::Relaxed),
            files: self.files.load(Ordering::Relaxed),
            dirs: self.dirs.load(Ordering::Relaxed),
            finished,
        }
    }
}

/// Starts adding up `root` on `threads` threads; returns at once.
pub fn start(root: &str, threads: usize) -> Arc<Sizing> {
    let sizing = Arc::new(Sizing {
        cancel: AtomicBool::new(false),
        bytes: AtomicU64::new(0),
        files: AtomicU64::new(0),
        dirs: AtomicU64::new(0),
        finished: AtomicBool::new(false),
    });
    let (s, root) = (sizing.clone(), root.to_string());
    std::thread::spawn(move || {
        walk::run(&root, threads, true, &s.cancel, |_dir, items| {
            let (mut bytes, mut files, mut dirs) = (0u64, 0u64, 0u64);
            for item in items {
                if item.is_dir() {
                    dirs += 1;
                } else {
                    files += 1;
                    bytes += item.size;
                }
            }
            s.bytes.fetch_add(bytes, Ordering::Relaxed);
            s.files.fetch_add(files, Ordering::Relaxed);
            s.dirs.fetch_add(dirs, Ordering::Relaxed);
        });
        s.finished.store(true, Ordering::Release);
    });
    sizing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_a_tree() {
        let root = std::env::temp_dir().join(format!("burrow_core_sizes_{}", std::process::id()));
        let deep = root.join("a").join("b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join("one"), vec![0u8; 100]).unwrap();
        std::fs::write(deep.join("two"), vec![0u8; 250]).unwrap();
        std::fs::write(deep.join(".hidden"), vec![0u8; 7]).unwrap();
        let s = start(root.to_str().unwrap(), 4);
        let t = loop {
            let t = s.totals();
            if t.finished {
                break t;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert_eq!(t, Totals { bytes: 357, files: 3, dirs: 2, finished: true });
        std::fs::remove_dir_all(&root).unwrap();
    }
}
