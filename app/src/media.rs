//! Media columns (Length, Dimensions, Bit rate), read from Windows' property system as
//! Explorer shows them. Only for the rows on screen and only when one of these columns is in
//! the layout: a row asks (rows.rs), one thread reads the file's properties, and the row is
//! redrawn when they come. Kept per path for the session.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Condvar, Mutex};

use windows_sys::core::GUID;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Media {
    pub length: String,
    pub dims: String,
    pub bitrate: String,
}

/// File types that have any of these (Windows knows more, but these are the ones people sort by).
pub fn is_media(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "m4v" | "mov" | "mkv" | "avi" | "wmv" | "webm" | "mpg" | "mpeg" | "ts" | "m2ts" | "3gp" | "flv"
            | "mp3" | "m4a" | "aac" | "flac" | "wav" | "wma" | "ogg" | "opus" | "aiff" | "aif"
            | "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "heif" | "avif" | "dng" | "cr2" | "nef" | "arw"
    )
}

static CACHE: Mutex<Option<HashMap<String, Media>>> = Mutex::new(None);

/// What's known for this file (None: not read yet; asked for if `ask`).
pub fn get(path: &str, ask: bool) -> Option<Media> {
    let key = path.to_lowercase();
    if let Some(m) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&key) {
        return Some(m.clone());
    }
    if ask {
        request(key);
    }
    None
}

/// The newest asks are read first: rows are asked for as they're drawn, so after a fast scroll
/// the rows now on screen go before the ones scrolled past. Only the last `KEEP` asks are kept;
/// older ones are dropped (and asked again if their row is drawn again), so the disk goes quiet
/// soon after scrolling stops.
const KEEP: usize = 256;

struct Queue {
    asked: std::collections::HashSet<String>,
    waiting: std::collections::VecDeque<String>,
}

static QUEUE: Mutex<Option<Queue>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();

fn request(key: String) {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let first = q.is_none();
    let q = q.get_or_insert_with(|| Queue { asked: Default::default(), waiting: Default::default() });
    if !q.asked.insert(key.clone()) {
        // still waiting (scrolled back to it): move it to the front of the line
        if let Some(i) = q.waiting.iter().position(|p| *p == key)
            && let Some(p) = q.waiting.remove(i)
        {
            q.waiting.push_back(p);
            WAKE.notify_one();
        }
        return;
    }
    q.waiting.push_back(key);
    if q.waiting.len() > KEEP
        && let Some(old) = q.waiting.pop_front()
    {
        q.asked.remove(&old);
    }
    if first {
        std::thread::spawn(reader);
    }
    WAKE.notify_one();
}

fn reader() {
    crate::shell::init_com();
    loop {
        let path = {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(p) = q.as_mut().and_then(|q| q.waiting.pop_back()) {
                    break p;
                }
                q = WAKE.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let m = read(&path);
        CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(path.clone(), m);
        let _ = slint::invoke_from_event_loop(move || crate::with(|s, _| s.rows.media_arrived(&path)));
    }
}

// ----- Windows' property system

#[repr(C)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}

#[repr(C)]
struct PropVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    val: [u64; 2],
}

#[repr(C)]
struct StoreVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_count: usize,
    get_at: usize,
    get_value: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32,
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHGetPropertyStoreFromParsingName(path: *const u16, bc: *mut c_void, flags: i32, riid: *const GUID, out: *mut *mut c_void) -> i32;
}
#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PropVariantClear(v: *mut PropVariant) -> i32;
}

const IID_IPROPERTYSTORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
const FMT_MEDIA: GUID = GUID::from_u128(0x64440490_4c8b_11d1_8b70_080036b11a03); // also audio
const FMT_VIDEO: GUID = GUID::from_u128(0x64440491_4c8b_11d1_8b70_080036b11a03);
const FMT_IMAGE: GUID = GUID::from_u128(0x6444048f_4c8b_11d1_8b70_080036b11a03);
const VT_UI4: u16 = 19;
const VT_UI8: u16 = 21;
const VT_I4: u16 = 3;
const VT_UI2: u16 = 18;

fn read(path: &str) -> Media {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let mut store: *mut c_void = std::ptr::null_mut();
    // GPS_DEFAULT: what the file's own property handler says (reads its header)
    if unsafe { SHGetPropertyStoreFromParsingName(wide.as_ptr(), std::ptr::null_mut(), 0, &IID_IPROPERTYSTORE, &mut store) } < 0 || store.is_null() {
        return Media::default();
    }
    let vt = unsafe { &**(store as *const *const StoreVtbl) };
    let num = |fmtid: GUID, pid: u32| -> Option<u64> {
        let key = PropertyKey { fmtid, pid };
        let mut v = PropVariant { vt: 0, r1: 0, r2: 0, r3: 0, val: [0; 2] };
        if unsafe { (vt.get_value)(store, &key, &mut v) } < 0 {
            return None;
        }
        let n = match v.vt {
            VT_UI8 => Some(v.val[0]),
            VT_UI4 | VT_I4 => Some(v.val[0] & 0xFFFF_FFFF),
            VT_UI2 => Some(v.val[0] & 0xFFFF),
            _ => None,
        };
        unsafe { PropVariantClear(&mut v) };
        n.filter(|&n| n > 0)
    };
    let duration = num(FMT_MEDIA, 3); // 100 ns units
    let (w, h) = match (num(FMT_VIDEO, 3), num(FMT_VIDEO, 4)) {
        (Some(w), Some(h)) => (Some(w), Some(h)),
        _ => (num(FMT_IMAGE, 3), num(FMT_IMAGE, 4)),
    };
    let bitrate = num(FMT_VIDEO, 43).or_else(|| num(FMT_VIDEO, 8)).or_else(|| num(FMT_MEDIA, 4)); // total, video, audio (bits/s)
    unsafe { (vt.release)(store) };
    Media {
        length: duration.map(|d| length_text(d / 10_000_000)).unwrap_or_default(),
        dims: w.zip(h).map(|(w, h)| format!("{w} × {h}")).unwrap_or_default(),
        bitrate: bitrate.map(bitrate_text).unwrap_or_default(),
    }
}

/// "3:07", "1:02:03".
pub fn length_text(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "320 kbps", "12.4 Mbps".
pub fn bitrate_text(bps: u64) -> String {
    if bps >= 1_000_000 { format!("{:.1} Mbps", bps as f64 / 1e6) } else { format!("{} kbps", (bps + 500) / 1000) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(length_text(187), "3:07");
        assert_eq!(length_text(3723), "1:02:03");
        assert_eq!(length_text(0), "0:00");
        assert_eq!(bitrate_text(320_000), "320 kbps");
        assert_eq!(bitrate_text(12_400_000), "12.4 Mbps");
        assert!(is_media("mkv") && is_media("flac") && !is_media("txt"));
    }
}
