//! Prototype: plain Win32 (Windows' own controls). A sidebar, a path bar with an Up button,
//! and a virtual list view (only the rows on screen are ever asked for) with Windows' icons.
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::collections::HashMap;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ID_SIDEBAR: usize = 1;
const ID_UP: usize = 2;

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Row {
    cells: [Vec<u16>; 3],
    icon: i32,
    is_dir: bool,
    name: String,
}

#[derive(Default)]
struct State {
    hwnd: HWND,
    sidebar: HWND,
    path: HWND,
    up: HWND,
    list: HWND,
    font: HFONT,
    places: Vec<String>,
    folder: String,
    rows: Vec<Row>,
    icons: HashMap<String, i32>,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State::default());
}

fn icon_index(icons: &mut HashMap<String, i32>, name: &str, is_dir: bool) -> i32 {
    let key = if is_dir { "\\dir".to_string() } else { name.rsplit('.').next().unwrap_or("").to_lowercase() };
    if let Some(&i) = icons.get(&key) {
        return i;
    }
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let probe = w(if is_dir { "folder" } else { name });
    let attrs = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    unsafe {
        SHGetFileInfoW(probe.as_ptr(), attrs, &mut info, size_of::<SHFILEINFOW>() as u32,
                       SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES);
    }
    icons.insert(key, info.iIcon);
    info.iIcon
}

fn navigate(folder: &str) {
    // The state is never borrowed while a message is sent: the list calls straight back
    // (LVN_GETDISPINFO) to read rows, which would otherwise find it already borrowed.
    let rows = proto_shared::read(folder);
    let (hwnd, path, list) = S.with(|s| { let s = s.borrow(); (s.hwnd, s.path, s.list) });
    match rows {
        Ok(rows) => {
            let count = S.with(|s| {
                let mut s = s.borrow_mut();
                let mut icons = std::mem::take(&mut s.icons);
                s.rows = rows
                    .into_iter()
                    .map(|r| Row {
                        icon: icon_index(&mut icons, &r.name, r.is_dir),
                        cells: [w(&r.name), w(&r.size), w(&r.modified)],
                        is_dir: r.is_dir,
                        name: r.name,
                    })
                    .collect();
                s.icons = icons;
                s.folder = folder.to_string();
                s.rows.len()
            });
            unsafe {
                SetWindowTextW(path, w(folder).as_ptr());
                SendMessageW(list, LVM_SETITEMCOUNT, count, 0);
                if count > 0 {
                    SendMessageW(list, LVM_ENSUREVISIBLE, 0, 0);
                }
                InvalidateRect(list, std::ptr::null(), 1);
            }
        }
        Err(e) => unsafe {
            MessageBoxW(hwnd, w(&e).as_ptr(), w("Burrow").as_ptr(), MB_OK | MB_ICONWARNING);
        },
    }
}

fn dpi(hwnd: HWND) -> i32 {
    unsafe { GetDpiForWindow(hwnd) as i32 }
}

fn make_font(dpi: i32) -> HFONT {
    unsafe {
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfHeight = -(9 * dpi / 72);
        lf.lfWeight = 400;
        lf.lfQuality = CLEARTYPE_QUALITY as u8;
        for (i, c) in "Segoe UI Variable Text".encode_utf16().enumerate() {
            lf.lfFaceName[i] = c;
        }
        CreateFontIndirectW(&lf)
    }
}

fn apply_font() {
    let (hwnd, handles, old) = S.with(|s| {
        let s = s.borrow();
        (s.hwnd, [s.sidebar, s.path, s.up, s.list], s.font)
    });
    let d = dpi(hwnd);
    let font = make_font(d);
    S.with(|s| s.borrow_mut().font = font);
    for h in handles {
        unsafe { SendMessageW(h, WM_SETFONT, font as usize, 1) };
    }
    for (i, wd) in [380, 100, 150].iter().enumerate() {
        unsafe { SendMessageW(handles[3], LVM_SETCOLUMNWIDTH, i, (wd * d / 96) as isize) };
    }
    if !old.is_null() {
        unsafe { DeleteObject(old) };
    }
}

fn layout() {
    S.with(|s| {
        let s = s.borrow();
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(s.hwnd, &mut rc) };
        let d = dpi(s.hwnd);
        let px = |v: i32| v * d / 96;
        let (side, bar, gap) = (px(190), px(30), px(6));
        unsafe {
            MoveWindow(s.sidebar, 0, 0, side, rc.bottom, 1);
            MoveWindow(s.up, side + gap, gap, px(60), bar, 1);
            MoveWindow(s.path, side + gap * 2 + px(60), gap, rc.right - side - gap * 3 - px(60), bar, 1);
            MoveWindow(s.list, side, bar + gap * 2, rc.right - side, rc.bottom - bar - gap * 2, 1);
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            layout();
            0
        }
        WM_DPICHANGED => {
            let r = unsafe { &*(lp as *const RECT) };
            unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top,
                                  SWP_NOZORDER | SWP_NOACTIVATE) };
            apply_font();
            layout();
            0
        }
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let code = (wp >> 16) as u32;
            if id == ID_SIDEBAR && code == LBN_SELCHANGE {
                let target = S.with(|s| {
                    let s = s.borrow();
                    let i = unsafe { SendMessageW(s.sidebar, LB_GETCURSEL, 0, 0) };
                    s.places.get(i as usize).cloned()
                });
                if let Some(t) = target {
                    navigate(&t);
                }
            } else if id == ID_UP {
                let up = S.with(|s| proto_shared::parent(&s.borrow().folder));
                if let Some(p) = up {
                    navigate(&p);
                }
            }
            0
        }
        WM_NOTIFY => {
            let hdr = unsafe { &*(lp as *const NMHDR) };
            if hdr.code == LVN_GETDISPINFOW {
                let di = unsafe { &mut *(lp as *mut NMLVDISPINFOW) };
                S.with(|s| {
                    let s = s.borrow();
                    if let Some(row) = s.rows.get(di.item.iItem as usize) {
                        if di.item.mask & LVIF_TEXT != 0 {
                            if let Some(cell) = row.cells.get(di.item.iSubItem as usize) {
                                // the list copies the text right away; the row keeps it alive
                                di.item.pszText = cell.as_ptr() as *mut u16;
                            }
                        }
                        if di.item.mask & LVIF_IMAGE != 0 {
                            di.item.iImage = row.icon;
                        }
                    }
                });
            } else if hdr.code == LVN_ITEMACTIVATE {
                let act = unsafe { &*(lp as *const NMITEMACTIVATE) };
                let target = S.with(|s| {
                    let s = s.borrow();
                    s.rows.get(act.iItem as usize).filter(|r| r.is_dir).map(|r| proto_shared::join(&s.folder, &r.name))
                });
                if let Some(t) = target {
                    navigate(&t);
                }
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn child(class: &str, text: &str, style: u32, ex: u32, parent: HWND, id: usize) -> HWND {
    unsafe {
        CreateWindowExW(ex, w(class).as_ptr(), w(text).as_ptr(), WS_CHILD | WS_VISIBLE | style,
                        0, 0, 10, 10, parent, id as HMENU, GetModuleHandleW(std::ptr::null()), std::ptr::null())
    }
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
        InitCommonControlsEx(&icc);
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = w("BurrowProtoWin32");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(0, class.as_ptr(), w("Burrow prototype – Win32").as_ptr(),
                                   WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1100, 700,
                                   std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        let sidebar = child("LISTBOX", "", WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32, 0, hwnd, ID_SIDEBAR);
        let up = child("BUTTON", "Up", BS_PUSHBUTTON as u32, 0, hwnd, ID_UP);
        let path = child("EDIT", "", ES_AUTOHSCROLL as u32 | ES_READONLY as u32, WS_EX_CLIENTEDGE, hwnd, 3);
        let list = child("SysListView32", "", LVS_REPORT | LVS_OWNERDATA | LVS_SHOWSELALWAYS | LVS_SHAREIMAGELISTS,
                         0, hwnd, 4);
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0,
                     (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        let mut info: SHFILEINFOW = std::mem::zeroed();
        let images = SHGetFileInfoW(w("C:\\").as_ptr(), 0, &mut info, size_of::<SHFILEINFOW>() as u32,
                                    SHGFI_SYSICONINDEX | SHGFI_SMALLICON);
        SendMessageW(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, images as isize);
        for (i, (title, right)) in [("Name", false), ("Size", true), ("Modified", false)].iter().enumerate() {
            let t = w(title);
            let col = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: if *right { LVCFMT_RIGHT } else { LVCFMT_LEFT },
                cx: 100,
                pszText: t.as_ptr() as *mut u16,
                ..std::mem::zeroed()
            };
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let places = proto_shared::places();
        for (label, _) in &places {
            SendMessageW(sidebar, LB_ADDSTRING, 0, w(label).as_ptr() as isize);
        }
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.hwnd = hwnd;
            s.sidebar = sidebar;
            s.up = up;
            s.path = path;
            s.list = list;
            s.places = places.into_iter().map(|(_, p)| p).collect();
        });
        apply_font();
        layout();
        navigate(&proto_shared::start_folder());
        ShowWindow(hwnd, SW_SHOW);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
