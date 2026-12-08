//! Everything (voidtools), over its IPC: the same WM_COPYDATA protocol as its SDK (QUERY2),
//! without the SDK's DLL. As in the Python app (burrow/everything.py).
//!
//! The questions go out from a thread of its own, with a hidden window for Everything's
//! answers: a slow or frozen Everything never holds up Burrow's window. Everything answers
//! only a window's newest question, so they're asked one at a time.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::shell::wide;

const WINDOW_CLASSES: [&str; 2] = ["EVERYTHING_TASKBAR_NOTIFICATION", "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)"];
const COPYDATA_QUERY2W: usize = 18;
pub const REQUEST_FULL_PATH: u32 = 0x4;
pub const REQUEST_SIZE: u32 = 0x10;
pub const REQUEST_DATE_MODIFIED: u32 = 0x40;
const ITEM_FOLDER: u32 = 0x1;
const SORT_NAME_ASC: u32 = 1;
const TIMEOUT: Duration = Duration::from_millis(1500);
/// FILETIME of 1970-01-01 (100 ns steps since 1601)
const UNIX_EPOCH_FT: i64 = 116_444_736_000_000_000;

/// One thing Everything found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub path: String,
    /// None: not indexed (folder sizes need "Index folder size" in Everything's options)
    pub size: Option<u64>,
    pub is_dir: bool,
    /// seconds since 1970
    pub mtime: Option<f64>,
}

fn everything_window() -> HWND {
    for class in WINDOW_CLASSES {
        let c = wide(class);
        let h = unsafe { FindWindowW(c.as_ptr(), null()) };
        if !h.is_null() {
            return h;
        }
    }
    null_mut()
}

/// Whether Everything is running (on this desktop).
pub fn running() -> bool {
    !everything_window().is_null()
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn i64_at(d: &[u8], at: usize) -> Option<i64> {
    d.get(at..at + 8).map(|b| i64::from_le_bytes(b.try_into().unwrap()))
}

/// Everything's answer (EVERYTHING_IPC_LIST2), with what `request` asked for in each item.
pub fn parse_list2(d: &[u8]) -> Vec<Found> {
    let (Some(num), Some(flags)) = (u32_at(d, 4), u32_at(d, 12)) else { return vec![] };
    let mut out = Vec::with_capacity(num.min(100_000) as usize);
    for i in 0..num as usize {
        let (Some(item_flags), Some(offset)) = (u32_at(d, 20 + i * 8), u32_at(d, 24 + i * 8)) else { break };
        let mut p = offset as usize;
        let mut f = Found { path: String::new(), size: None, is_dir: item_flags & ITEM_FOLDER != 0, mtime: None };
        if flags & REQUEST_FULL_PATH != 0 {
            let Some(n) = u32_at(d, p) else { break };
            p += 4;
            let Some(bytes) = d.get(p..p + n as usize * 2) else { break };
            let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            f.path = String::from_utf16_lossy(&units);
            p += (n as usize + 1) * 2;
        }
        if flags & REQUEST_SIZE != 0 {
            let Some(sz) = i64_at(d, p) else { break };
            p += 8;
            f.size = (sz >= 0).then_some(sz as u64);
        }
        if flags & REQUEST_DATE_MODIFIED != 0 {
            let Some(ft) = i64_at(d, p) else { break };
            f.mtime = (ft > UNIX_EPOCH_FT).then(|| (ft - UNIX_EPOCH_FT) as f64 / 1e7);
        }
        out.push(f);
    }
    out
}

/// A question for Everything, and what to do with the answer (None: no answer).
struct Ask {
    search: String,
    request: u32,
    limit: u32,
    done: Box<dyn FnOnce(Option<Vec<Found>>) + Send>,
}

thread_local! {
    /// the answer being waited for, and the answer once it came
    static WAITING: Cell<usize> = const { Cell::new(0) };
    static ANSWER: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && lparam != 0 {
        let cds = unsafe { &*(lparam as *const COPYDATASTRUCT) };
        if cds.dwData == WAITING.get() && !cds.lpData.is_null() {
            // only valid during this call: copied
            let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) }.to_vec();
            ANSWER.with(|a| *a.borrow_mut() = Some(bytes));
            return 1;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The thread that asks: a hidden window for the answers, one question at a time.
fn asker() -> &'static Mutex<Sender<Ask>> {
    static TX: OnceLock<Mutex<Sender<Ask>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Ask>();
        std::thread::spawn(move || {
            let class = wide("BurrowEverythingClient");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), lpszClassName: class.as_ptr(), ..unsafe { std::mem::zeroed() } };
            unsafe { RegisterClassW(&wc) };
            let hwnd = unsafe { CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null()) };
            let mut id = 0x4255usize;
            for ask in rx {
                id += 1;
                let answer = if hwnd.is_null() { None } else { ask_now(hwnd, id, &ask) };
                (ask.done)(answer.map(|d| parse_list2(&d)));
            }
        });
        Mutex::new(tx)
    })
}

fn ask_now(hwnd: HWND, id: usize, ask: &Ask) -> Option<Vec<u8>> {
    let target = everything_window();
    if target.is_null() {
        return None;
    }
    // EVERYTHING_IPC_QUERY2: reply window, reply id, search flags, offset, max results,
    // request flags, sort; then the search text
    let mut payload = Vec::new();
    for v in [hwnd as usize as u32, id as u32, 0, 0, ask.limit, ask.request, SORT_NAME_ASC] {
        payload.extend_from_slice(&v.to_le_bytes());
    }
    for u in ask.search.encode_utf16().chain([0]) {
        payload.extend_from_slice(&u.to_le_bytes());
    }
    let cds = COPYDATASTRUCT { dwData: COPYDATA_QUERY2W, cbData: payload.len() as u32, lpData: payload.as_ptr() as *mut _ };
    WAITING.set(id);
    ANSWER.with(|a| a.borrow_mut().take());
    let mut result = 0usize;
    // SMTO_ABORTIFHUNG: a frozen Everything can't freeze this thread either
    let ok = unsafe {
        SendMessageTimeoutW(target, WM_COPYDATA, hwnd as WPARAM, &cds as *const _ as LPARAM, SMTO_ABORTIFHUNG, TIMEOUT.as_millis() as u32, &mut result)
    };
    if ok == 0 || result == 0 {
        return None;
    }
    // the answer comes as a message to our window a few ms later
    let start = Instant::now();
    loop {
        if let Some(a) = ANSWER.with(|a| a.borrow_mut().take()) {
            return Some(a);
        }
        let left = TIMEOUT.saturating_sub(start.elapsed());
        if left.is_zero() {
            return None;
        }
        unsafe {
            MsgWaitForMultipleObjects(0, null(), 0, left.as_millis() as u32, QS_ALLINPUT);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Asks Everything; `done` runs on Everything's own thread (None if it isn't running or
/// didn't answer in time).
pub fn query(search: String, request: u32, limit: u32, done: impl FnOnce(Option<Vec<Found>>) + Send + 'static) {
    let ask = Ask { search, request, limit, done: Box::new(done) };
    if let Err(e) = asker().lock().unwrap().send(ask) {
        (e.0.done)(None);
    }
}

/// Everything's search for `text` anywhere under `folder` (its own syntax: several words,
/// wildcards, ext:…).
pub fn under(folder: &str, text: &str) -> String {
    format!("\"{}\\\" {text}", folder.trim_end_matches('\\').replace('"', ""))
}

/// Everything's search for the folders right inside `folder` (their sizes).
pub fn subfolders(folder: &str) -> String {
    let parent = if folder.len() > 3 { folder.trim_end_matches('\\') } else { folder };
    format!("parent:\"{}\" folder:", parent.replace('"', ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer as Everything builds it: header, item table, then each item's data.
    #[test]
    fn reads_everythings_answer() {
        let items = [("C:\\d\\Photos", 1234i64, true, UNIX_EPOCH_FT + 10_000_000), ("C:\\d\\a.txt", -1, false, 0)];
        let flags = REQUEST_FULL_PATH | REQUEST_SIZE | REQUEST_DATE_MODIFIED;
        let mut data_part = Vec::new();
        let mut table = Vec::new();
        let start = 20 + items.len() * 8;
        for (path, size, dir, ft) in items {
            table.extend_from_slice(&(dir as u32).to_le_bytes());
            table.extend_from_slice(&((start + data_part.len()) as u32).to_le_bytes());
            let units: Vec<u16> = path.encode_utf16().collect();
            data_part.extend_from_slice(&(units.len() as u32).to_le_bytes());
            for u in units.iter().chain([&0]) {
                data_part.extend_from_slice(&u.to_le_bytes());
            }
            data_part.extend_from_slice(&size.to_le_bytes());
            data_part.extend_from_slice(&ft.to_le_bytes());
        }
        let mut d = Vec::new();
        for v in [2u32, 2, 0, flags, SORT_NAME_ASC] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend(table);
        d.extend(data_part);
        let found = parse_list2(&d);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], Found { path: "C:\\d\\Photos".into(), size: Some(1234), is_dir: true, mtime: Some(1.0) });
        assert_eq!(found[1], Found { path: "C:\\d\\a.txt".into(), size: None, is_dir: false, mtime: None });
        assert!(parse_list2(&d[..30]).len() < 2); // cut short: no panic
        assert_eq!(under("C:\\d\\", "x y"), "\"C:\\d\\\" x y");
        assert_eq!(subfolders("C:\\"), "parent:\"C:\\\" folder:");
        assert_eq!(subfolders("C:\\d\\"), "parent:\"C:\\d\" folder:");
    }

    /// Asks the Everything that's running (none: skipped). Not run by default:
    /// `cargo test --release -- --ignored real_everything`
    #[test]
    #[ignore]
    fn real_everything() {
        if !running() {
            return;
        }
        let ask = |search: String, request: u32| {
            let (tx, rx) = std::sync::mpsc::channel();
            query(search, request, 100, move |f| tx.send(f).unwrap());
            rx.recv().unwrap().expect("Everything didn't answer")
        };
        let found = ask(under(r"C:\Windows", "notepad.exe"), REQUEST_FULL_PATH | REQUEST_SIZE | REQUEST_DATE_MODIFIED);
        let np = found.iter().find(|f| f.path.eq_ignore_ascii_case(r"C:\Windows\notepad.exe"));
        println!("{} found; {np:?}", found.len());
        let dirs = ask(subfolders(r"C:\Windows"), REQUEST_FULL_PATH | REQUEST_SIZE);
        println!("{} folders in C:\\Windows; first {:?}", dirs.len(), dirs.first());
        assert!(dirs.iter().all(|f| f.is_dir && f.path.to_lowercase().starts_with(r"c:\windows\")));
        assert!(!dirs.is_empty());
    }
}
