//! Pictures for Thumbnails and River (part 8.9), as in the Python app (burrow/thumbs.py):
//! Windows' own thumbnails (the ones Explorer shows, mostly from its cache), except JPEGs on
//! this computer, which the core decodes at reduced size (faster than Windows the first time).
//! Made on three threads, newest request first (what's on screen now), and kept in a small
//! memory cache on the window's thread. Files without a thumbnail keep their icon.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use crate::shell;

/// Made once at this size, scaled down when drawn.
pub const THUMB_PX: u32 = 320;
const WORKERS: usize = 3;
/// About this many bytes of pictures at most; the least recently shown go first.
const CACHE_BYTES: usize = 96 << 20;
/// Pictures that arrive within this long are shown together.
const BATCH: Duration = Duration::from_millis(60);

/// A file as of its last change (a changed file is a new picture).
pub type Key = (String, u64);

pub fn key(path: String, mtime: f64) -> Key {
    (path, mtime.to_bits())
}

struct Queue {
    /// newest last: taken first
    stack: Vec<Key>,
    queued: HashSet<Key>,
    workers: usize,
}

static QUEUE: std::sync::LazyLock<Mutex<Queue>> = std::sync::LazyLock::new(|| Mutex::new(Queue { stack: Vec::new(), queued: HashSet::new(), workers: 0 }));

struct Cache {
    pictures: HashMap<Key, (Image, usize, u64, f32)>,
    bytes: usize,
    tick: u64,
    failed: HashSet<Key>,
    timer: Timer,
    arrived: Option<fn()>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache {
        pictures: HashMap::new(),
        bytes: 0,
        tick: 0,
        failed: HashSet::new(),
        timer: Timer::default(),
        arrived: None,
    });
}

/// What to call (on the window's thread) when pictures arrived.
pub fn on_arrival(f: fn()) {
    CACHE.with(|c| c.borrow_mut().arrived = Some(f));
}

/// The picture, if it's made; else it's asked for (and None).
pub fn get(k: &Key) -> Option<Image> {
    let got = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.tick += 1;
        let tick = c.tick;
        if let Some(p) = c.pictures.get_mut(k) {
            p.2 = tick;
            return Some(Some(p.0.clone()));
        }
        if c.failed.contains(k) { Some(None) } else { None }
    });
    match got {
        Some(answer) => answer,
        None => {
            request(k.clone());
            None
        }
    }
}

/// A picture's shape, once it's made.
pub fn aspect(k: &Key) -> Option<f32> {
    CACHE.with(|c| c.borrow().pictures.get(k).map(|p| p.3))
}

fn request(k: Key) {
    let start = {
        let mut q = QUEUE.lock().unwrap();
        if q.queued.insert(k.clone()) {
            q.stack.push(k);
            if q.stack.len() > 400 {
                // scrolled far past these: forget them
                let old = q.stack.remove(0);
                q.queued.remove(&old);
            }
        }
        let start = q.workers < WORKERS;
        if start {
            q.workers += 1;
        }
        start
    };
    if start {
        std::thread::spawn(worker);
    }
}

/// Another folder: stop making pictures for the one before.
pub fn drop_queue() {
    let mut q = QUEUE.lock().unwrap();
    q.stack.clear();
    q.queued.clear();
}

fn worker() {
    shell::init_com();
    loop {
        let k = {
            let mut q = QUEUE.lock().unwrap();
            match q.stack.pop() {
                Some(k) => k,
                None => {
                    q.workers -= 1;
                    return;
                }
            }
        };
        let pic = make(&k.0);
        let _ = slint::invoke_from_event_loop(move || arrived(k, pic));
    }
}

/// A picture of the file (straight RGBA), at most THUMB_PX on its longer side.
fn make(path: &str) -> Option<shell::RawIcon> {
    let pic = fast_jpeg(path, THUMB_PX).or_else(|| shell::thumbnail(path, THUMB_PX as i32))?;
    Some(shrink(pic, THUMB_PX))
}

/// A big picture of the file (Space), at most `max` on its longer side; not cached.
pub fn big(path: &str, max: u32) -> Option<shell::RawIcon> {
    let pic = fast_jpeg(path, max).or_else(|| shell::thumbnail(path, max as i32))?;
    Some(shrink(pic, max))
}

const CLOUD_ONLY: u32 = 0x1000 | 0x40000 | 0x400000; // offline, recall on open / on data access

/// A JPEG on this computer, decoded by the core; None to ask Windows (not a JPEG, on a share,
/// only in the cloud (reading it would download it), or something the decoder leaves to
/// Windows).
fn fast_jpeg(path: &str, max: u32) -> Option<shell::RawIcon> {
    let lower = path.to_lowercase();
    if ![".jpg", ".jpeg", ".jpe", ".jfif"].iter().any(|e| lower.ends_with(e)) || shell::is_remote(path) {
        return None;
    }
    use std::os::windows::fs::MetadataExt;
    if std::fs::metadata(path).ok()?.file_attributes() & CLOUD_ONLY != 0 {
        return None;
    }
    let t = burrow_core::jpeg::thumbnail(path, max.min(u16::MAX as u32) as u16).ok()?;
    let mut rgba = t.bgra;
    for p in rgba.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(shell::RawIcon { width: t.width, height: t.height, rgba })
}

/// Scales a picture down (averaging) so its longer side is at most `max`.
pub fn shrink(p: shell::RawIcon, max: u32) -> shell::RawIcon {
    let (w, h) = (p.width, p.height);
    if w <= max && h <= max {
        return p;
    }
    let scale = max as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1));
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * w + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += p.rgba[i + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    shell::RawIcon { width: nw, height: nh, rgba: out }
}

fn arrived(k: Key, pic: Option<shell::RawIcon>) {
    QUEUE.lock().unwrap().queued.remove(&k);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        match pic {
            Some(p) if p.width > 0 && p.height > 0 => {
                let bytes = p.rgba.len();
                let aspect = p.width as f32 / p.height as f32;
                let img = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&p.rgba, p.width, p.height));
                c.tick += 1;
                let tick = c.tick;
                c.bytes += bytes;
                c.pictures.insert(k, (img, bytes, tick, aspect));
                while c.bytes > CACHE_BYTES && c.pictures.len() > 1 {
                    let Some(oldest) = c.pictures.iter().min_by_key(|(_, v)| v.2).map(|(k, _)| k.clone()) else { break };
                    if let Some(v) = c.pictures.remove(&oldest) {
                        c.bytes -= v.1;
                    }
                }
            }
            _ => {
                c.failed.insert(k);
            }
        }
        if let (Some(f), false) = (c.arrived, c.timer.running()) {
            c.timer.start(TimerMode::SingleShot, BATCH, f);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_by_averaging() {
        // 4x2 pixels: left half black, right half white -> 2x1: black, white
        let mut rgba = vec![];
        for _y in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 0 } else { 255 };
                rgba.extend([v, v, v, 255]);
            }
        }
        let s = shrink(shell::RawIcon { width: 4, height: 2, rgba }, 2);
        assert_eq!((s.width, s.height), (2, 1));
        assert_eq!(s.rgba, vec![0, 0, 0, 255, 255, 255, 255, 255]);
    }
}
