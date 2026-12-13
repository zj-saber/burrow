//! Burrow's own title bar (setting windows_title_bar off, the default): no Windows caption;
//! the window buttons are drawn at the top right, the tab row (or the menu bar) moves the
//! window, the edges still resize it (answered here, as Windows would for its own frame) and
//! Windows still snaps it, shades it and rounds its corners. Alt or F10 shows the menu bar for
//! a moment, as in Explorer.

use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::{with, Frame, MainWindow, State};

static CUSTOM: AtomicBool = AtomicBool::new(false);
static ALT_ALONE: AtomicBool = AtomicBool::new(false);

pub fn custom(s: &State) -> bool {
    !s.settings.bool("windows_title_bar", false)
}

/// At start, and when the setting changes.
pub fn apply(s: &State, ui: &MainWindow) {
    let on = custom(s);
    CUSTOM.store(on, Ordering::Relaxed);
    let f = ui.global::<Frame>();
    f.set_custom(on);
    if let Some(h) = crate::menu::hwnd(ui) {
        shade(h, on);
    }
}

/// Before the window shows: with Burrow's title bar or Windows'.
pub fn start(ui: &MainWindow, on: bool) {
    CUSTOM.store(on, Ordering::Relaxed);
    ui.global::<Frame>().set_custom(on);
    attach(ui);
}

fn attach(ui: &MainWindow) {
    let f = ui.global::<Frame>();
    let weak = ui.as_weak();
    f.on_start_move(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| {
                let _ = w.drag_window();
            });
        }
    });
    let weak = ui.as_weak();
    f.on_minimize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| w.set_minimized(true));
        }
    });
    let weak = ui.as_weak();
    f.on_toggle_max(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| w.set_maximized(!w.is_maximized()));
            sync_max(&ui);
        }
    });
    let weak = ui.as_weak();
    f.on_close(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
        }
    });
    ui.on_resized(|| with(|_, ui| sync_max(ui)));
}

fn sync_max(ui: &MainWindow) {
    let max = ui.window().with_winit_window(|w| w.is_maximized()).unwrap_or(false);
    ui.global::<Frame>().set_maximized(max);
}

/// Once the window exists: its messages are watched (edges, Alt), and it's shaded.
pub fn watch() {
    let done = with(|s, ui| {
        let Some(h) = crate::menu::hwnd(ui) else { return false };
        unsafe { SetWindowSubclass(h, Some(on_message), 0xF4A3, 0) };
        set_icon(h);
        shade(h, custom(s));
        sync_max(ui);
        true
    });
    if !done {
        slint::Timer::single_shot(std::time::Duration::from_millis(200), watch);
    }
}

/// The exe's own icon (resource 1) on the window itself, big and small, so the taskbar and Alt+Tab
/// show it even where Windows has cached an older icon for the exe's path.
fn set_icon(h: HWND) {
    unsafe {
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        for (kind, w, hgt) in [(ICON_BIG, SM_CXICON, SM_CYICON), (ICON_SMALL, SM_CXSMICON, SM_CYSMICON)] {
            let icon = LoadImageW(module, 1 as _, IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(hgt), LR_DEFAULTCOLOR);
            if !icon.is_null() {
                SendMessageW(h, WM_SETICON, kind as WPARAM, icon as LPARAM);
            }
        }
    }
}

/// Windows' shadow and (Windows 11) round corners for a window without its frame.
fn shade(h: HWND, on: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
    use windows_sys::Win32::UI::Controls::MARGINS;
    let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: if on { 1 } else { 0 }, cyBottomHeight: 0 };
    let round: i32 = if on { 2 } else { 0 }; // DWMWCP_ROUND, else as Windows likes
    unsafe {
        DwmExtendFrameIntoClientArea(h, &m);
        DwmSetWindowAttribute(h, 33, (&round as *const i32).cast(), 4); // DWMWA_WINDOW_CORNER_PREFERENCE
    }
}

/// Which edge a point is on (screen coordinates), for resizing; 0 inside.
pub fn edge(r: &RECT, x: i32, y: i32, b: i32) -> u32 {
    let (l, t, rt, bt) = (x < r.left + b, y < r.top + b, x >= r.right - b, y >= r.bottom - b);
    match (l, t, rt, bt) {
        (true, true, _, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, _, true, true) => HTBOTTOMRIGHT,
        (true, ..) => HTLEFT,
        (_, true, ..) => HTTOP,
        (_, _, true, _) => HTRIGHT,
        (.., true) => HTBOTTOM,
        _ => 0,
    }
}

unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if CUSTOM.load(Ordering::Relaxed) {
        if msg == WM_NCHITTEST {
            let r = unsafe { DefSubclassProc(h, msg, wp, lp) };
            if r as u32 == HTCLIENT && unsafe { IsZoomed(h) } == 0 {
                let mut rect: RECT = unsafe { std::mem::zeroed() };
                unsafe { GetWindowRect(h, &mut rect) };
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(h) }.max(96) as i32;
                let e = edge(&rect, x, y, 5 * dpi / 96);
                if e != 0 {
                    return e as LRESULT;
                }
            }
            return r;
        }
    }
    // Alt pressed and let go with nothing else between, or F10: the menu bar shows for a
    // moment (winit keeps these keys from Windows' own menu mode, so they're watched here)
    const VK_MENU: usize = 0x12;
    const VK_F10: usize = 0x79;
    match msg {
        WM_SYSKEYDOWN | WM_KEYDOWN if wp == VK_MENU => {
            if lp & (1 << 30) == 0 {
                ALT_ALONE.store(true, Ordering::Relaxed); // not a repeat
            }
        }
        WM_SYSKEYDOWN | WM_KEYDOWN => {
            ALT_ALONE.store(false, Ordering::Relaxed);
            if wp == VK_F10 && unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) } >= 0 {
                let _ = slint::invoke_from_event_loop(|| with(|s, ui| alt_pressed(s, ui)));
            }
        }
        WM_SYSKEYUP | WM_KEYUP if wp == VK_MENU => {
            if ALT_ALONE.swap(false, Ordering::Relaxed) {
                let _ = slint::invoke_from_event_loop(|| with(|s, ui| alt_pressed(s, ui)));
            }
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL => ALT_ALONE.store(false, Ordering::Relaxed),
        _ => {}
    }
    unsafe { DefSubclassProc(h, msg, wp, lp) }
}

/// Alt: the menu bar shows (if it's hidden), or goes again.
fn alt_pressed(s: &mut State, ui: &MainWindow) {
    if !ui.get_menubar_shown() {
        ui.set_menubar_peek(!ui.get_menubar_peek());
    }
    crate::probe(s, ui);
}

/// A click, Esc or a menu chosen: the menu bar shown by Alt goes.
pub fn unpeek(ui: &MainWindow) {
    if ui.get_menubar_peek() {
        ui.set_menubar_peek(false);
    }
}
