//! Searching a folder and everything under it by name, on a few threads.
//!
//! A search runs in the background and collects hits; the caller takes what's new every so
//! often (`take`) until it's `done`, or cancels it. It stops by itself at `limit` hits.
//! Links and junctions aren't followed (no loops, no duplicates); folders that can't be
//! read (access denied) are skipped.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::listing::{self, Item};

const ATTR_REPARSE: u32 = 0x400;

/// What to look for: every word must match the name (case-insensitive). A word with * or ?
/// matches the whole name as a wildcard pattern; any other word matches anywhere in it.
#[derive(Debug, Clone)]
pub struct Query {
    words: Vec<Word>,
}

#[derive(Debug, Clone)]
enum Word {
    Part(String),
    Pattern(Vec<char>),
}

impl Query {
    pub fn new(text: &str) -> Query {
        let words = text
            .split_whitespace()
            .map(|w| {
                let w = w.to_lowercase();
                if w.contains(['*', '?']) { Word::Pattern(w.chars().collect()) } else { Word::Part(w) }
            })
            .collect();
        Query { words }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn matches(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        self.words.iter().all(|w| match w {
            Word::Part(p) => lower.contains(p.as_str()),
            Word::Pattern(p) => {
                let n: Vec<char> = lower.chars().collect();
                wildcard(p, &n)
            }
        })
    }
}

/// * any run of characters, ? any one character; iterative with backtracking to the last *.
fn wildcard(p: &[char], n: &[char]) -> bool {
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub path: String,
    pub item: Item,
}

/// The state shared by a search's threads and whoever is collecting its hits.
pub struct Search {
    cancel: AtomicBool,
    found: AtomicUsize,
    hits: Mutex<Vec<Hit>>,
    finished: AtomicBool,
}

impl Search {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    /// Hits found since the last call, and whether the search has finished (after which no
    /// more will come).
    pub fn take(&self) -> (Vec<Hit>, bool) {
        let finished = self.finished.load(Ordering::Acquire);
        let hits = std::mem::take(&mut *self.hits.lock().unwrap());
        (hits, finished)
    }
}

struct Queue {
    dirs: VecDeque<String>,
    busy: usize,
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with(['\\', '/']) { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

/// Starts searching `root` and everything under it on `threads` threads.
pub fn start(root: &str, query: Query, show_hidden: bool, limit: usize, threads: usize) -> Arc<Search> {
    let search = Arc::new(Search {
        cancel: AtomicBool::new(false),
        found: AtomicUsize::new(0),
        hits: Mutex::new(Vec::new()),
        finished: AtomicBool::new(false),
    });
    let queue = Arc::new((Mutex::new(Queue { dirs: VecDeque::from([root.to_string()]), busy: 0 }), Condvar::new()));
    let query = Arc::new(query);
    let left = Arc::new(AtomicUsize::new(threads.max(1)));
    for _ in 0..threads.max(1) {
        let (search, queue, query, left) = (search.clone(), queue.clone(), query.clone(), left.clone());
        std::thread::spawn(move || {
            // a panic in one folder mustn't leave the search unfinished forever
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                worker(&search, &queue, &query, show_hidden, limit)
            }));
            if ran.is_err() {
                // it died holding a folder: the others would wait for it forever, so stop all
                search.cancel();
                queue.1.notify_all();
            }
            if left.fetch_sub(1, Ordering::AcqRel) == 1 {
                search.finished.store(true, Ordering::Release);
            }
        });
    }
    search
}

fn worker(search: &Search, queue: &(Mutex<Queue>, Condvar), query: &Query, show_hidden: bool, limit: usize) {
    let (lock, cv) = queue;
    loop {
        let dir = {
            let mut q = lock.lock().unwrap();
            loop {
                if search.cancelled() {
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
        let mut mine = Vec::new();
        if let Ok(items) = listing::list_dir(&dir, show_hidden) {
            for item in items {
                if search.cancelled() {
                    break;
                }
                let path = join(&dir, &item.name);
                if item.is_dir() && item.attrs & ATTR_REPARSE == 0 {
                    subdirs.push(path.clone());
                }
                if query.matches(&item.name) {
                    if search.found.fetch_add(1, Ordering::AcqRel) >= limit {
                        search.cancel();
                        break;
                    }
                    mine.push(Hit { path, item });
                }
            }
        }
        if !mine.is_empty() {
            search.hits.lock().unwrap().extend(mine);
        }
        let mut q = lock.lock().unwrap();
        q.busy -= 1;
        // breadth-first: shallow matches turn up before deep ones
        q.dirs.extend(subdirs);
        cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_wildcards() {
        let q = Query::new("Photo 2024");
        assert!(q.matches("Holiday photo 2024.jpg"));
        assert!(!q.matches("Holiday photo 2023.jpg"));
        let q = Query::new("*.JPG");
        assert!(q.matches("a.jpg") && q.matches(".jpg") && !q.matches("a.jpg.txt"));
        let q = Query::new("img_??.png");
        assert!(q.matches("IMG_01.png") && !q.matches("IMG_1.png"));
        let q = Query::new("a*b*c");
        assert!(q.matches("aXXbYYc") && q.matches("abc") && !q.matches("acb"));
        assert!(Query::new("   ").is_empty());
    }

    #[test]
    fn finds_deep_matches_and_stops_at_the_limit() {
        let root = std::env::temp_dir().join(format!("burrow_core_search_{}", std::process::id()));
        let deep = root.join("one").join("two").join("three");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join("match top.txt"), b"").unwrap();
        std::fs::write(deep.join("MATCH deep.txt"), b"").unwrap();
        std::fs::write(deep.join("other.txt"), b"").unwrap();
        for i in 0..50 {
            std::fs::write(root.join("one").join(format!("many match {i}")), b"").unwrap();
        }
        let wait = |s: &Arc<Search>| {
            let mut all = Vec::new();
            loop {
                let (hits, done) = s.take();
                all.extend(hits);
                if done {
                    break all;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let s = start(root.to_str().unwrap(), Query::new("match"), true, 1000, 4);
        let all = wait(&s);
        assert_eq!(all.len(), 52);
        assert!(all.iter().any(|h| h.path.ends_with("three\\MATCH deep.txt")));
        let s = start(root.to_str().unwrap(), Query::new("match"), true, 10, 4);
        assert_eq!(wait(&s).len(), 10);
        let s = start(root.to_str().unwrap(), Query::new("nothing"), true, 10, 4);
        assert!(wait(&s).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
