//! Windows' own previewers in Space: the ones Explorer's preview pane uses (Edge for PDF, Office
//! for Word, Excel and PowerPoint, Outlook for mail, Windows Media Player for video and music).
//! Each runs in Windows' preview process (prevhost.exe), so one that fails can't take Burrow
//! down. They draw into a window of ours laid over Space's picture area. The COM work runs on a
//! thread of its own (starting a previewer can take a moment), never the window's.
//!
//! Only for the types in RICH: pictures and text are drawn by Burrow itself (faster, and
//! zoomable), so PowerToys' web-page previewers for code, SVG and Markdown are left alone.
//!
//! Video and music don't wait for a previewer (Windows 11 often has none for them): Media
//! Foundation's player (MFPlay, the same decoders as Windows' Media Player) draws into the
//! same window. PLAYER stands for it where a previewer's class goes; while it plays, its
//! place and length are told to look::media_status a few times a second.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH};
use windows_sys::Win32::System::Com::{CLSIDFromString, CoCreateInstance, CoInitializeEx, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::{AssocQueryStringW, SHCreateItemFromParsingName, SHCreateStreamOnFileEx};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::shell::wide;

/// The types a Windows previewer is asked for (if one is installed).
pub const RICH: &[&str] = &[
    "pdf", "doc", "docx", "docm", "dot", "dotx", "rtf", "odt", "xls", "xlsx", "xlsm", "xlsb", "xltx", "ods", "ppt", "pptx", "pptm",
    "pps", "ppsx", "potx", "odp", "msg", "eml", "vsd", "vsdx", "pub", "one", "mp4", "m4v", "mkv", "avi", "wmv", "mov", "webm",
    "mpg", "mpeg", "3gp", "mp3", "wav", "wma", "m4a", "flac", "aac", "ogg", "opus",
];

const IID_PREVIEW: GUID = GUID::from_u128(0x8895b1c6_b41f_4c1c_a562_0d564250836f);
const IID_INIT_FILE: GUID = GUID::from_u128(0xb7d14566_0509_4cce_a71f_0a554233bd9b);
const IID_INIT_STREAM: GUID = GUID::from_u128(0xb824b49d_22ac_4161_ac8a_9916e8fa3f7f);
const IID_INIT_ITEM: GUID = GUID::from_u128(0x7f73be3f_fb79_493c_a6c7_7ee14e245841);
const IID_SHELLITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);

/// Stands for Media Foundation's player where a previewer's class goes.
pub const PLAYER: GUID = GUID::from_u128(0);

/// The types Media Foundation's player plays (video and music).
pub const MEDIA: &[&str] = &[
    "mp4", "m4v", "mkv", "avi", "wmv", "mov", "webm", "mpg", "mpeg", "3gp", "ts", "m2ts", "mts", "mp3", "wav", "wma", "m4a",
    "flac", "aac", "ogg", "opus", "aiff", "aif",
];

pub fn is_media(ext: &str) -> bool {
    MEDIA.contains(&ext.to_ascii_lowercase().as_str())
}

/// What shows a file: the player for video and music, else Windows' previewer for the type.
pub fn shower_for(ext: &str) -> Option<GUID> {
    if is_media(ext) { Some(PLAYER) } else { handler_for(ext) }
}

fn same_guid(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

/// Windows' previewer for a file type (its class), if there's one and the type is in RICH.
pub fn handler_for(ext: &str) -> Option<GUID> {
    let ext = ext.to_ascii_lowercase();
    if !RICH.contains(&ext.as_str()) {
        return None;
    }
    let mut buf = [0u16; 64];
    let mut n = buf.len() as u32;
    let iid = wide("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
    // ASSOCSTR_SHELLEXTENSION: the handler registered for the type, wherever it's registered
    if unsafe { AssocQueryStringW(0, 16, wide(&format!(".{ext}")).as_ptr(), iid.as_ptr(), buf.as_mut_ptr(), &mut n) } != 0 {
        return None;
    }
    let mut g: GUID = unsafe { std::mem::zeroed() };
    (unsafe { CLSIDFromString(buf.as_ptr(), &mut g) } == 0).then_some(g)
}

// ----- COM by hand (as shell.rs does): a method from the object's table
unsafe fn method<T: Copy>(obj: *mut c_void, i: usize) -> T {
    unsafe {
        let table = *(obj as *const *const usize);
        std::mem::transmute_copy(&*table.add(i))
    }
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = method(obj, 2);
            f(obj);
        }
    }
}

unsafe fn query(obj: *mut c_void, iid: &GUID) -> *mut c_void {
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = method(obj, 0);
        let mut out = null_mut();
        if f(obj, iid, &mut out) == 0 { out } else { null_mut() }
    }
}

// ----- the previewer thread
enum Cmd {
    Show { token: u64, path: String, clsid: GUID, host: isize, w: i32, h: i32 },
    Size(i32, i32),
    Unload,
    /// the player: pause or go on, and jump to a place (0..1 of its length)
    Toggle,
    Seek(f32),
}

struct Worker {
    tx: Mutex<Sender<Cmd>>,
    thread: u32,
}

static WORKER: OnceLock<Worker> = OnceLock::new();

fn send(c: Cmd) {
    let w = WORKER.get_or_init(|| {
        let (tx, rx) = channel();
        let (id_tx, id_rx) = channel();
        std::thread::spawn(move || run(rx, id_tx));
        Worker { tx: Mutex::new(tx), thread: id_rx.recv().unwrap_or(0) }
    });
    if let Ok(tx) = w.tx.lock() {
        let _ = tx.send(c);
    }
    unsafe { PostThreadMessageW(w.thread, WM_APP, 0, 0) };
}

/// The previewer shown now (its objects, as numbers: they stay on this thread).
#[derive(Default)]
struct Current {
    handler: usize,
    keep: usize,
    /// Media Foundation's player (IMFPMediaPlayer), and the file's token for its news
    player: usize,
    token: u64,
    /// the thread timer that asks the player where it is (its id, as Windows gave it)
    timer: usize,
}

/// A PROPVARIANT holding a 64-bit number (VT_I8), as the player's places are given.
#[repr(C)]
struct Pv {
    vt: u16,
    r: [u16; 3],
    val: i64,
    pad: i64,
}

const VT_I8: u16 = 20;
const VT_UI8: u16 = 21; // the length comes as this
// IMFPMediaPlayer's table (mfplay.h)
const MFP_PLAY: usize = 3;
const MFP_PAUSE: usize = 4;
const MFP_SET_POSITION: usize = 7;
const MFP_GET_POSITION: usize = 8;
const MFP_GET_DURATION: usize = 9;
const MFP_GET_STATE: usize = 13;
const MFP_UPDATE_VIDEO: usize = 32;
const MFP_SHUTDOWN: usize = 38;
const MFP_STATE_PLAYING: i32 = 2;

type CreatePlayer = unsafe extern "system" fn(*const u16, i32, u32, *mut c_void, HWND, *mut *mut c_void) -> i32;

fn create_player() -> Option<CreatePlayer> {
    static F: OnceLock<usize> = OnceLock::new();
    let f = *F.get_or_init(|| unsafe {
        let lib = LoadLibraryW(wide("mfplay.dll").as_ptr());
        if lib.is_null() {
            return 0;
        }
        GetProcAddress(lib, c"MFPCreateMediaPlayer".as_ptr().cast()).map_or(0, |f| f as usize)
    });
    (f != 0).then(|| unsafe { std::mem::transmute::<usize, CreatePlayer>(f) })
}

impl Current {
    unsafe fn show(&mut self, path: &str, clsid: &GUID, host: isize, w: i32, h: i32) -> bool {
        unsafe {
            if same_guid(clsid, &PLAYER) {
                let Some(create) = create_player() else { return false };
                let mut p = null_mut();
                // starts playing at once (Play was pressed, or Space opened on it)
                if create(wide(path).as_ptr(), 1, 0, null_mut(), host as HWND, &mut p) != 0 || p.is_null() {
                    return false;
                }
                self.player = p as usize;
                self.timer = SetTimer(null_mut(), 0, 250, None);
                return true;
            }
            let mut ph = null_mut();
            if CoCreateInstance(clsid, null_mut(), CLSCTX_LOCAL_SERVER, &IID_PREVIEW, &mut ph) != 0 || ph.is_null() {
                return false;
            }
            self.handler = ph as usize;
            if !self.init(ph, path) {
                self.unload();
                return false;
            }
            let rect = RECT { left: 0, top: 0, right: w, bottom: h };
            let set_window: unsafe extern "system" fn(*mut c_void, HWND, *const RECT) -> i32 = method(ph, 3);
            let do_preview: unsafe extern "system" fn(*mut c_void) -> i32 = method(ph, 5);
            if set_window(ph, host as HWND, &rect) != 0 || do_preview(ph) != 0 {
                self.unload();
                return false;
            }
            true
        }
    }

    /// The previewer is given the file: by name, as a stream, or as a shell item, whichever it takes.
    unsafe fn init(&mut self, ph: *mut c_void, path: &str) -> bool {
        unsafe {
            let name = wide(path);
            let init = query(ph, &IID_INIT_FILE);
            if !init.is_null() {
                let f: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32 = method(init, 3);
                let ok = f(init, name.as_ptr(), 0) == 0; // STGM_READ
                release(init);
                return ok;
            }
            let init = query(ph, &IID_INIT_STREAM);
            if !init.is_null() {
                let mut stream = null_mut();
                let mut ok = SHCreateStreamOnFileEx(name.as_ptr(), 0x40, 0, 0, null_mut(), &mut stream) == 0; // read, others may too
                if ok {
                    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> i32 = method(init, 3);
                    ok = f(init, stream, 0) == 0;
                    self.keep = stream as usize;
                }
                release(init);
                return ok;
            }
            let init = query(ph, &IID_INIT_ITEM);
            if !init.is_null() {
                let mut item = null_mut();
                let mut ok = SHCreateItemFromParsingName(name.as_ptr(), null_mut(), &IID_SHELLITEM, &mut item) == 0;
                if ok {
                    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> i32 = method(init, 3);
                    ok = f(init, item, 0) == 0;
                    self.keep = item as usize;
                }
                release(init);
                return ok;
            }
            false
        }
    }

    unsafe fn size(&self, w: i32, h: i32) {
        if self.player != 0 {
            unsafe {
                let p = self.player as *mut c_void;
                let update: unsafe extern "system" fn(*mut c_void) -> i32 = method(p, MFP_UPDATE_VIDEO);
                update(p);
            }
        }
        if self.handler != 0 {
            unsafe {
                let ph = self.handler as *mut c_void;
                let set_rect: unsafe extern "system" fn(*mut c_void, *const RECT) -> i32 = method(ph, 4);
                set_rect(ph, &RECT { left: 0, top: 0, right: w, bottom: h });
            }
        }
    }

    /// The player's place, length (ms) and whether it plays, if it's on.
    unsafe fn status(&self) -> Option<(i64, i64, bool)> {
        if self.player == 0 {
            return None;
        }
        unsafe {
            let p = self.player as *mut c_void;
            let any: GUID = std::mem::zeroed(); // MFP_POSITIONTYPE_100NS
            let get_pos: unsafe extern "system" fn(*mut c_void, *const GUID, *mut Pv) -> i32 = method(p, MFP_GET_POSITION);
            let get_len: unsafe extern "system" fn(*mut c_void, *const GUID, *mut Pv) -> i32 = method(p, MFP_GET_DURATION);
            let get_state: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 = method(p, MFP_GET_STATE);
            let mut pos: Pv = std::mem::zeroed();
            let mut len: Pv = std::mem::zeroed();
            let mut state = 0;
            let number = |v: &Pv| matches!(v.vt, VT_I8 | VT_UI8).then_some(v.val / 10_000);
            let at = if get_pos(p, &any, &mut pos) == 0 { number(&pos).unwrap_or(0) } else { 0 };
            let total = if get_len(p, &any, &mut len) == 0 { number(&len).unwrap_or(0) } else { 0 };
            get_state(p, &mut state);
            Some((at, total, state == MFP_STATE_PLAYING))
        }
    }

    unsafe fn toggle(&self) {
        if let Some((at, total, playing)) = unsafe { self.status() } {
            unsafe {
                let p = self.player as *mut c_void;
                if !playing && total > 0 && at >= total - 100 {
                    self.seek(0.0); // at the end: from the start again
                }
                let f: unsafe extern "system" fn(*mut c_void) -> i32 = method(p, if playing { MFP_PAUSE } else { MFP_PLAY });
                f(p);
            }
        }
    }

    unsafe fn seek(&self, f: f32) {
        if let Some((_, total, _)) = unsafe { self.status() } {
            if total <= 0 {
                return;
            }
            unsafe {
                let p = self.player as *mut c_void;
                let any: GUID = std::mem::zeroed();
                let at = Pv { vt: VT_I8, r: [0; 3], val: (total as f64 * f.clamp(0.0, 1.0) as f64) as i64 * 10_000, pad: 0 };
                let set: unsafe extern "system" fn(*mut c_void, *const GUID, *const Pv) -> i32 = method(p, MFP_SET_POSITION);
                set(p, &any, &at);
            }
        }
    }

    unsafe fn unload(&mut self) {
        unsafe {
            if self.player != 0 {
                if self.timer != 0 {
                    KillTimer(null_mut(), self.timer);
                }
                let p = self.player as *mut c_void;
                let shutdown: unsafe extern "system" fn(*mut c_void) -> i32 = method(p, MFP_SHUTDOWN);
                shutdown(p);
                release(p);
            }
            if self.handler != 0 {
                let ph = self.handler as *mut c_void;
                let unload: unsafe extern "system" fn(*mut c_void) -> i32 = method(ph, 6);
                unload(ph);
                release(ph);
            }
            release(self.keep as *mut c_void);
        }
        *self = Current::default();
    }
}

fn run(rx: Receiver<Cmd>, id: Sender<u32>) {
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE); // this thread's message queue
        let _ = id.send(GetCurrentThreadId());
        let mut cur = Current::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP && msg.hwnd.is_null() {
                let cmds: Vec<Cmd> = rx.try_iter().collect();
                // only the last file asked for is opened (the arrow held down passes many)
                let last = cmds.iter().rposition(|c| matches!(c, Cmd::Show { .. }));
                for (i, c) in cmds.into_iter().enumerate() {
                    match c {
                        Cmd::Show { token, path, clsid, host, w, h } if Some(i) == last => {
                            cur.unload();
                            let ok = cur.show(&path, &clsid, host, w, h);
                            cur.token = token;
                            let _ = slint::invoke_from_event_loop(move || crate::look::previewer_done(token, ok));
                        }
                        Cmd::Show { .. } => {}
                        Cmd::Size(w, h) => cur.size(w, h),
                        Cmd::Unload => cur.unload(),
                        Cmd::Toggle => cur.toggle(),
                        Cmd::Seek(f) => cur.seek(f),
                    }
                }
                tell(&cur);
            } else if msg.message == WM_TIMER && msg.hwnd.is_null() {
                tell(&cur);
            } else {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// The player's place and length go to the window (look::media_status).
fn tell(cur: &Current) {
    if let Some((at, total, playing)) = unsafe { cur.status() } {
        let token = cur.token;
        let _ = slint::invoke_from_event_loop(move || crate::look::media_status(token, at, total, playing));
    }
}

// ----- the window the previewer draws in (the window's thread)
thread_local! {
    static HOST: Cell<isize> = const { Cell::new(0) };
    static SHOWING: Cell<bool> = const { Cell::new(false) };
}

fn host(parent: HWND) -> HWND {
    let h = HOST.get();
    if h != 0 {
        return h as HWND;
    }
    unsafe {
        let class = wide("BurrowPreviewer");
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_proc),
            hInstance: inst,
            hbrBackground: GetStockObject(BLACK_BRUSH) as _,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let h = CreateWindowExW(0, class.as_ptr(), null(), WS_CHILD | WS_CLIPCHILDREN, 0, 0, 1, 1, parent, null_mut(), inst, null());
        HOST.set(h as isize);
        h
    }
}

/// A click on the player pauses it or goes on (the previewers have their own controls).
unsafe extern "system" fn host_proc(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_LBUTTONUP {
        send(Cmd::Toggle);
        return 0;
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}

/// The player: pause or go on.
pub fn toggle() {
    if SHOWING.get() {
        send(Cmd::Toggle);
    }
}

/// The player: jump to `f` (0..1) of its length.
pub fn seek(f: f32) {
    if SHOWING.get() {
        send(Cmd::Seek(f));
    }
}

/// Space's picture area in window pixels.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Opens the previewer for `path` over `area` (answered by look::previewer_done).
pub fn show(parent: HWND, token: u64, path: &str, clsid: GUID, area: Area) {
    let h = host(parent);
    unsafe { SetWindowPos(h, HWND_TOP, area.x, area.y, area.w.max(1), area.h.max(1), SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    SHOWING.set(true);
    send(Cmd::Show { token, path: path.to_string(), clsid, host: h as isize, w: area.w.max(1), h: area.h.max(1) });
}

/// Space's picture area moved or changed size.
pub fn moved(area: Area) {
    let h = HOST.get();
    if h != 0 && SHOWING.get() {
        unsafe { SetWindowPos(h as HWND, HWND_TOP, area.x, area.y, area.w.max(1), area.h.max(1), SWP_NOACTIVATE) };
        send(Cmd::Size(area.w.max(1), area.h.max(1)));
    }
}

/// Something is drawn over Space (a menu, a dialog, the palette): the previewer steps aside.
pub fn covered(yes: bool) {
    let h = HOST.get();
    if h != 0 && SHOWING.get() {
        unsafe { ShowWindow(h as HWND, if yes { SW_HIDE } else { SW_SHOWNA }) };
    }
}

/// The previewer opened: the keys stay with Burrow (Space and Esc close, the arrows move on).
pub fn opened(parent: HWND) {
    unsafe { SetFocus(parent) };
}

/// No previewer any more (Space closed, another file, or it failed).
pub fn hide() {
    let h = HOST.get();
    if h != 0 && SHOWING.get() {
        unsafe { ShowWindow(h as HWND, SW_HIDE) };
        SHOWING.set(false);
        send(Cmd::Unload);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_rich_types() {
        assert!(super::handler_for("txt").is_none());
        assert!(super::handler_for("png").is_none());
        assert!(super::handler_for("").is_none());
    }

    #[test]
    fn media_plays_in_burrow() {
        assert!(super::is_media("MP4") && super::is_media("flac"));
        assert!(!super::is_media("pdf") && !super::is_media(""));
        assert!(super::same_guid(&super::shower_for("mkv").unwrap(), &super::PLAYER));
    }
}
