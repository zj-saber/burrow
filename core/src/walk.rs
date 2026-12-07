//! Walking a folder and everything under it on a few threads, breadth-first.
//!
//! Each folder is read once (listing::list_dir) and handed to `visit`. Links and junctions
//! aren't followed (no loops, no counting anything twice); folders that can't be read
//! (access denied) are skipped. Stops early when `cancel` is set.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

use crate::listing::{self, Item};

pub const ATTR_REPARSE: u32 = 0x400;

struct Queue {
    dirs: VecDeque<String>,
    busy: usize,
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with(['\\', '/']) { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

/// Walks `root` (blocking until done or cancelled), calling visit(folder, its entries) for
/// every folder that could be read, from `threads` threads at once.
pub fn run<F>(root: &str, threads: usize, show_hidden: bool, cancel: &AtomicBool, visit: F)
where
    F: Fn(&str, &[Item]) + Sync,
{
    let queue = (Mutex::new(Queue { dirs: VecDeque::from([root.to_string()]), busy: 0 }), Condvar::new());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    worker(&queue, show_hidden, cancel, &visit)
                }));
                if ran.is_err() {
                    // it died holding a folder: the others would wait for it forever
                    cancel.store(true, Ordering::Relaxed);
                    queue.1.notify_all();
                }
            });
        }
    });
}

fn worker<F>(queue: &(Mutex<Queue>, Condvar), show_hidden: bool, cancel: &AtomicBool, visit: &F)
where
    F: Fn(&str, &[Item]),
{
    let (lock, cv) = queue;
    loop {
        let dir = {
            let mut q = lock.lock().unwrap();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    cv.notify_all();
                    return;
                }
                if let Some(d) = q.dirs.pop_front() {
                    q.busy += 1;
                    break d;
                }
                if q.busy == 0 {
                    cv.notify_all(); // nothing queued and nobody working: all done
                    return;
                }
                q = cv.wait(q).unwrap();
            }
        };
        let mut subdirs = Vec::new();
        if let Ok(items) = listing::list_dir(&dir, show_hidden) {
            for item in &items {
                if item.is_dir() && item.attrs & ATTR_REPARSE == 0 {
                    subdirs.push(join(&dir, &item.name));
                }
            }
            if !cancel.load(Ordering::Relaxed) {
                visit(&dir, &items);
            }
        }
        let mut q = lock.lock().unwrap();
        q.busy -= 1;
        q.dirs.extend(subdirs); // breadth-first: shallow folders before deep ones
        cv.notify_all();
    }
}
