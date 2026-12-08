//! What comes from Windows itself: icons, Explorer's type names, the special folders, drives,
//! and opening files the way Explorer does (with its SmartScreen and download checks).

use std::collections::HashMap;
use std::ptr::{null, null_mut};

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::GUID;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

fn from_buf(b: &[u16]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}

pub fn init_com() {
    unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
}

/// A Windows icon as a Slint image (straight RGBA, at the icon's own pixel size).
fn icon_image(icon: HICON) -> Option<Image> {
    if icon.is_null() {
        return None;
    }
    unsafe {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(icon, &mut ii) == 0 {
            DestroyIcon(icon);
            return None;
        }
        let mut bm: BITMAP = std::mem::zeroed();
        let src = if !ii.hbmColor.is_null() { ii.hbmColor } else { ii.hbmMask };
        GetObjectW(src, size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _);
        let (w, h) = (bm.bmWidth, if ii.hbmColor.is_null() { bm.bmHeight / 2 } else { bm.bmHeight });
        let dc = GetDC(null_mut());
        let read = |hbm: HBITMAP| -> Vec<u8> {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut px = vec![0u8; (w * h * 4) as usize];
            GetDIBits(dc, hbm, 0, h as u32, px.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
            px
        };
        let mut px = if !ii.hbmColor.is_null() { read(ii.hbmColor) } else { vec![0u8; (w * h * 4) as usize] };
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            // an old-style icon without alpha: the mask says what's see-through
            let mask = read(ii.hbmMask);
            for (p, m) in px.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                p[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2); // BGRA -> RGBA
        }
        ReleaseDC(null_mut(), dc);
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        DeleteObject(ii.hbmMask);
        DestroyIcon(icon);
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, w as u32, h as u32)))
    }
}

fn file_info(path: &str, attrs: u32, flags: u32) -> Option<SHFILEINFOW> {
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let p = wide(path);
    let ok = unsafe { SHGetFileInfoW(p.as_ptr(), attrs, &mut info, size_of::<SHFILEINFOW>() as u32, flags) };
    (ok != 0).then_some(info)
}

/// Icons and type names by kind, cached: one Windows call per extension, never per file, and
/// never touching the disk (so a slow or network folder costs nothing extra).
#[derive(Default)]
pub struct Shell {
    icons: HashMap<String, Image>,
    types: HashMap<String, String>,
}

impl Shell {
    pub fn type_name(&mut self, ext: &str, is_dir: bool) -> String {
        if is_dir {
            return "File folder".into();
        }
        if ext.is_empty() {
            return "File".into();
        }
        if let Some(t) = self.types.get(ext) {
            return t.clone();
        }
        let t = file_info(&format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES)
            .map(|i| from_buf(&i.szTypeName))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("{} File", ext.to_uppercase()));
        self.types.insert(ext.to_string(), t.clone());
        t
    }

    pub fn icon(&mut self, ext: &str, is_dir: bool) -> Image {
        let key = if is_dir { "\\dir".to_string() } else { ext.to_string() };
        if let Some(i) = self.icons.get(&key) {
            return i.clone();
        }
        let (probe, attrs) = if is_dir { ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY) } else { (format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL) };
        let img = file_info(&probe, attrs, SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES)
            .and_then(|i| icon_image(i.hIcon))
            .unwrap_or_default();
        self.icons.insert(key, img.clone());
        img
    }
}

/// The icon of a real, local folder (its own icon: Desktop, Downloads…). Only for the
/// sidebar's few known folders.
pub fn path_icon(path: &str) -> Image {
    file_info(path, 0, SHGFI_ICON | SHGFI_SMALLICON).and_then(|i| icon_image(i.hIcon)).unwrap_or_default()
}

fn stock_icon(id: SHSTOCKICONID) -> Image {
    let mut info: SHSTOCKICONINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
    if unsafe { SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_SMALLICON, &mut info) } != 0 {
        return Image::default();
    }
    icon_image(info.hIcon).unwrap_or_default()
}

fn known_folder(id: &GUID) -> Option<String> {
    let mut p: windows_sys::core::PWSTR = null_mut();
    unsafe {
        let ok = SHGetKnownFolderPath(id, 0, null_mut(), &mut p) == 0;
        let s = from_wide(p);
        CoTaskMemFree(p as *const _);
        (ok && !s.is_empty()).then_some(s)
    }
}

pub struct Place {
    pub label: String,
    pub path: String,
    pub icon: Image,
}

pub fn home() -> String {
    known_folder(&FOLDERID_Profile).unwrap_or_else(|| std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into()))
}

/// Home and the user's special folders that exist.
pub fn places() -> Vec<Place> {
    let mut v = vec![];
    for (label, id) in [
        ("Home", &FOLDERID_Profile),
        ("Desktop", &FOLDERID_Desktop),
        ("Documents", &FOLDERID_Documents),
        ("Downloads", &FOLDERID_Downloads),
        ("Pictures", &FOLDERID_Pictures),
        ("Music", &FOLDERID_Music),
        ("Videos", &FOLDERID_Videos),
    ] {
        if let Some(path) = known_folder(id) {
            if std::path::Path::new(&path).is_dir() {
                v.push(Place { label: label.into(), icon: path_icon(&path), path });
            }
        }
    }
    v
}

/// The drives, as "Local Disk (C:)". Labels are read only from fixed and removable drives:
/// asking a network share or a CD drive can take seconds.
// GetDriveTypeW's answers
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

pub fn drives() -> Vec<Place> {
    let mask = unsafe { GetLogicalDrives() };
    let mut v = vec![];
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let kind = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
        let (fallback, icon) = match kind {
            DRIVE_REMOVABLE => ("USB Drive", SIID_DRIVEREMOVE),
            DRIVE_REMOTE => ("Network Drive", SIID_DRIVENET),
            DRIVE_CDROM => ("DVD Drive", SIID_DRIVECD),
            DRIVE_RAMDISK => ("RAM Disk", SIID_DRIVERAM),
            _ => ("Local Disk", SIID_DRIVEFIXED),
        };
        let mut label = String::new();
        if kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE {
            let mut buf = [0u16; 261];
            let ok = unsafe {
                GetVolumeInformationW(wide(&root).as_ptr(), buf.as_mut_ptr(), buf.len() as u32, null_mut(), null_mut(), null_mut(), null_mut(), 0)
            };
            if ok != 0 {
                label = from_buf(&buf);
            }
        }
        if label.is_empty() {
            label = fallback.into();
        }
        v.push(Place { label: format!("{label} ({letter}:)"), path: root, icon: stock_icon(icon) });
    }
    v
}

/// Opens a file with its default app, through the shell like a double-click in Explorer.
pub fn open(path: &str) -> Result<(), String> {
    let file = wide(path);
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_FLAG_NO_UI;
    sei.lpFile = file.as_ptr();
    sei.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut sei) } != 0 {
        Ok(())
    } else {
        Err(os_message(unsafe { GetLastError() }))
    }
}

/// Windows' own text for an error code, without the trailing period.
pub fn os_message(code: u32) -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::*;
    let mut buf = [0u16; 512];
    let n = unsafe {
        FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, null(), code, 0, buf.as_mut_ptr(), buf.len() as u32, null())
    };
    let s = String::from_utf16_lossy(&buf[..n as usize]);
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { format!("Windows error {code}") } else { s }
}

/// "2026-12-07 16:45" in local time (daylight saving as it was on that date), from Unix seconds.
pub fn local_time(unix: f64) -> String {
    use windows_sys::Win32::System::Time::*;
    let ft = (unix * 1e7) as i64 + 116_444_736_000_000_000;
    if ft <= 0 {
        return String::new();
    }
    let ft = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0 {
            return String::new();
        }
        format!("{:04}-{:02}-{:02} {:02}:{:02}", local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute)
    }
}
