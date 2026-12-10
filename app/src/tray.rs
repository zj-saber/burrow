//! Ready in the background (the Python app's `run_in_background`): a tray icon while Burrow
//! runs, closing the window hides it (Burrow stays ready for Win+E, a folder opened from
//! anywhere, or a click on the icon), and Burrow starts with Windows, hidden. Turned on in
//! the palette; off by default.
//!
//! The icon lives on a thread of its own with a message-only window; a click or the menu
//! sends a command to the window's thread.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::shell::wide;

/// What the icon asks for.
#[derive(Clone, Copy, Debug)]
pub enum Command {
    Open,
    NewTab,
    Quit,
}

const CALLBACK: u32 = WM_APP + 1;
const ID_OPEN: usize = 1;
const ID_NEW_TAB: usize = 2;
const ID_QUIT: usize = 3;

/// The icon's window (0: none).
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static HANDLER: OnceLock<fn(Command)> = OnceLock::new();
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// Shows the icon (if it isn't already); `handler` runs on the window's thread.
pub fn start(handler: fn(Command)) {
    if WINDOW.load(Ordering::SeqCst) != 0 {
        return;
    }
    let _ = HANDLER.set(handler);
    WINDOW.store(-1, Ordering::SeqCst); // starting
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(|| unsafe { run() })
        .ok();
}

/// Takes the icon away (when the switch goes off, and as Burrow ends).
pub fn stop() {
    let h = WINDOW.swap(0, Ordering::SeqCst);
    if h > 0 {
        unsafe { PostMessageW(h as HWND, WM_CLOSE, 0, 0) };
    }
}

/// Is the icon there (for the probe)?
pub fn shown() -> bool {
    WINDOW.load(Ordering::SeqCst) != 0
}

unsafe fn data(h: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = h;
    d.uID = 1;
    d
}

unsafe fn add(h: HWND) {
    unsafe {
        let mut d = data(h);
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = CALLBACK;
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        d.hIcon = LoadImageW(module, 1 as _, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_DEFAULTCOLOR) as HICON;
        if d.hIcon.is_null() {
            d.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        }
        let tip = wide("Burrow");
        d.szTip[..tip.len()].copy_from_slice(&tip);
        Shell_NotifyIconW(NIM_ADD, &d);
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &d);
    }
}

unsafe fn run() {
    unsafe {
        let class = wide("BurrowTray");
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::SeqCst);
        let h = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), module, std::ptr::null());
        if h.is_null() {
            WINDOW.store(0, Ordering::SeqCst);
            return;
        }
        // stopped while starting?
        if WINDOW.compare_exchange(-1, h as isize, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            DestroyWindow(h);
            return;
        }
        add(h);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn send(c: Command) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(f) = HANDLER.get() {
            f(c);
        }
    });
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            CALLBACK => {
                // version 4: the event in the low word of lParam
                match (l as u32) & 0xFFFF {
                    NIN_SELECT | WM_LBUTTONUP => send(Command::Open),
                    WM_CONTEXTMENU | WM_RBUTTONUP => {
                        let menu = CreatePopupMenu();
                        AppendMenuW(menu, MF_STRING, ID_OPEN, wide("Open Burrow").as_ptr());
                        AppendMenuW(menu, MF_STRING, ID_NEW_TAB, wide("New tab").as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                        AppendMenuW(menu, MF_STRING, ID_QUIT, wide("Quit Burrow").as_ptr());
                        SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
                        let mut p = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut p);
                        // the menu closes when clicked elsewhere only if its window is in front
                        SetForegroundWindow(h);
                        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, h, std::ptr::null());
                        DestroyMenu(menu);
                        match id as usize {
                            ID_OPEN => send(Command::Open),
                            ID_NEW_TAB => send(Command::NewTab),
                            ID_QUIT => send(Command::Quit),
                            _ => {}
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                let d = data(h);
                Shell_NotifyIconW(NIM_DELETE, &d);
                DestroyWindow(h);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            // Explorer started again: the icon is put back
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::SeqCst) => {
                add(h);
                0
            }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}
