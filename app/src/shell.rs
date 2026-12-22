//! What comes from Windows itself: icons, Explorer's type names, the special folders, drives,
//! and opening files the way Explorer does (with its SmartScreen and download checks).
//!
//! Everything that asks Windows (and so may wait on a disk) can run on any thread: icons come
//! back as plain pixels (`RawIcon`); the window thread turns them into images.

use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::{Arc, LazyLock, Mutex};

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

/// Every thread that asks the shell for something needs this first.
pub fn init_com() {
    unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
}

/// An icon's pixels: straight RGBA, at the icon's own size.
pub struct RawIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RawIcon {
    pub fn image(&self) -> slint::Image {
        slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&self.rgba, self.width, self.height))
    }
}

/// Copies a Windows icon's pixels and frees the icon.
fn raw_icon(icon: HICON) -> Option<RawIcon> {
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
        let read = |hbm: HBITMAP| bitmap_bgra(hbm, w, h);
        let mut px = if !ii.hbmColor.is_null() { read(ii.hbmColor) } else { vec![0u8; (w.max(0) * h.max(0) * 4) as usize] };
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
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        DeleteObject(ii.hbmMask);
        DestroyIcon(icon);
        (w > 0 && h > 0).then(|| RawIcon { width: w as u32, height: h as u32, rgba: px })
    }
}

/// A bitmap's pixels, top row first: B, G, R, A.
fn bitmap_bgra(hbm: HBITMAP, w: i32, h: i32) -> Vec<u8> {
    unsafe {
        let dc = GetDC(null_mut());
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut px = vec![0u8; (w.max(0) * h.max(0) * 4) as usize];
        GetDIBits(dc, hbm, 0, h as u32, px.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
        ReleaseDC(null_mut(), dc);
        px
    }
}

/// Windows' own thumbnail of a file (the one Explorer shows, mostly from its cache), about
/// `px` on its longer side; None when it has none (only an icon).
pub fn thumbnail(path: &str, px: i32) -> Option<RawIcon> {
    const IID_IMAGE_FACTORY: GUID = GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);
    type GetImage = unsafe extern "system" fn(*mut core::ffi::c_void, SIZE, i32, *mut HBITMAP) -> i32;
    type Release = unsafe extern "system" fn(*mut core::ffi::c_void) -> u32;
    let w = wide(path);
    let mut obj: *mut core::ffi::c_void = null_mut();
    unsafe {
        if SHCreateItemFromParsingName(w.as_ptr(), null_mut(), &IID_IMAGE_FACTORY, &mut obj) != 0 || obj.is_null() {
            return None;
        }
        let vtbl = *(obj as *const *const usize);
        let get: GetImage = std::mem::transmute(*vtbl.add(3));
        let release: Release = std::mem::transmute(*vtbl.add(2));
        let mut hbm: HBITMAP = null_mut();
        // SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY
        let hr = get(obj, SIZE { cx: px, cy: px }, 0x1 | 0x8, &mut hbm);
        release(obj);
        if hr != 0 || hbm.is_null() {
            return None;
        }
        let mut bm: BITMAP = std::mem::zeroed();
        GetObjectW(hbm, size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _);
        let (bw, bh) = (bm.bmWidth, bm.bmHeight.abs());
        let mut rgba = if bw > 0 && bh > 0 { bitmap_bgra(hbm, bw, bh) } else { vec![] };
        DeleteObject(hbm);
        if rgba.is_empty() {
            return None;
        }
        let opaque = rgba.chunks_exact(4).all(|p| p[3] == 0); // no alpha at all: a photo
        for p in rgba.chunks_exact_mut(4) {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            } else if p[3] > 0 && p[3] < 255 {
                // premultiplied: back to straight
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Some(RawIcon { width: bw as u32, height: bh as u32, rgba })
    }
}

/// On another computer (a share or a mapped network drive).
pub fn is_remote(path: &str) -> bool {
    if path.starts_with("\\\\") {
        return true;
    }
    let root: String = path.chars().take(3).collect();
    let w = wide(&root);
    unsafe { GetDriveTypeW(w.as_ptr()) == 4 } // DRIVE_REMOTE
}

/// Icon sizes beyond the small one: Windows' image lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconSize {
    Small,
    Large,
    Huge,
    Jumbo,
}

impl IconSize {
    /// The icon for rows `px` high (the slider): the smallest that's big enough.
    pub fn for_px(px: i32) -> IconSize {
        match px {
            ..=16 => IconSize::Small,
            17..=32 => IconSize::Large,
            _ => IconSize::Huge,
        }
    }
}

/// A kind's icon from the system image list (32, 48 or 256 px).
fn list_icon(probe: &str, attrs: u32, size: IconSize) -> Option<RawIcon> {
    let which = match size {
        IconSize::Small => 1,
        IconSize::Large => 0,
        IconSize::Huge => 2,
        IconSize::Jumbo => 4,
    };
    let index = file_info(probe, attrs, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES)?.iIcon;
    icon_at(index, which)
}

/// Icon `index` of the system image list `which` (0 large, 1 small, 2 extra large, 4 jumbo).
fn icon_at(index: i32, which: i32) -> Option<RawIcon> {
    const IID_IMAGE_LIST: GUID = GUID::from_u128(0x46eb5926_582e_4017_9fdf_e8998daa0950);
    type GetIcon = unsafe extern "system" fn(*mut core::ffi::c_void, i32, u32, *mut HICON) -> i32;
    type Release = unsafe extern "system" fn(*mut core::ffi::c_void) -> u32;
    let mut list: *mut core::ffi::c_void = null_mut();
    unsafe {
        if SHGetImageList(which, &IID_IMAGE_LIST, &mut list) != 0 || list.is_null() {
            return None;
        }
        let vtbl = *(list as *const *const usize);
        let get: GetIcon = std::mem::transmute(*vtbl.add(10));
        let release: Release = std::mem::transmute(*vtbl.add(2));
        let mut icon: HICON = null_mut();
        let hr = get(list, index, 1, &mut icon); // ILD_TRANSPARENT
        release(list);
        if hr != 0 {
            return None;
        }
        raw_icon(icon)
    }
}

/// Whether a jumbo icon is really a small one in a big empty square (kinds without a big icon).
fn mostly_empty(i: &RawIcon) -> bool {
    let (w, h) = (i.width as usize, i.height as usize);
    let (mut maxx, mut maxy) = (0, 0);
    for y in 0..h {
        for x in 0..w {
            if i.rgba[(y * w + x) * 4 + 3] > 8 {
                maxx = maxx.max(x);
                maxy = maxy.max(y);
            }
        }
    }
    maxx < w / 4 && maxy < h / 4
}

fn file_info(path: &str, attrs: u32, flags: u32) -> Option<SHFILEINFOW> {
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let p = wide(path);
    let ok = unsafe { SHGetFileInfoW(p.as_ptr(), attrs, &mut info, size_of::<SHFILEINFOW>() as u32, flags) };
    (ok != 0).then_some(info)
}

/// The cache key for an icon by kind.
pub fn icon_key(ext: &str, is_dir: bool) -> String {
    if is_dir { "\\dir".to_string() } else { ext.to_string() }
}

/// Type names and icons by kind, shared by all threads: one Windows call per extension,
/// never per file, and never touching the disk.
#[derive(Default)]
pub struct Kinds {
    types: Mutex<HashMap<String, String>>,
    icons: Mutex<HashMap<String, Arc<RawIcon>>>,
}

pub static KINDS: LazyLock<Kinds> = LazyLock::new(Kinds::default);

impl Kinds {
    pub fn type_name(&self, ext: &str, is_dir: bool) -> String {
        if is_dir {
            return "File folder".into();
        }
        if ext.is_empty() {
            return "File".into();
        }
        if let Some(t) = self.types.lock().unwrap().get(ext) {
            return t.clone();
        }
        let t = file_info(&format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES)
            .map(|i| from_buf(&i.szTypeName))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("{} File", ext.to_uppercase()));
        self.types.lock().unwrap().insert(ext.to_string(), t.clone());
        t
    }

    /// A kind's icon at another size than the list's small one.
    pub fn icon_at(&self, ext: &str, is_dir: bool, size: IconSize) -> Option<Arc<RawIcon>> {
        if size == IconSize::Small {
            return self.icon(ext, is_dir);
        }
        let key = format!("{}@{size:?}", icon_key(ext, is_dir));
        if let Some(i) = self.icons.lock().unwrap().get(&key) {
            return Some(i.clone());
        }
        let (probe, attrs) = if is_dir { ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY) } else { (format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL) };
        let mut raw = list_icon(&probe, attrs, size);
        if size == IconSize::Jumbo && raw.as_ref().is_none_or(mostly_empty) {
            raw = list_icon(&probe, attrs, IconSize::Huge);
        }
        let raw = Arc::new(raw?);
        self.icons.lock().unwrap().insert(key, raw.clone());
        Some(raw)
    }

    pub fn icon(&self, ext: &str, is_dir: bool) -> Option<Arc<RawIcon>> {
        let key = icon_key(ext, is_dir);
        if let Some(i) = self.icons.lock().unwrap().get(&key) {
            return Some(i.clone());
        }
        let (probe, attrs) = if is_dir { ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY) } else { (format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL) };
        let raw = Arc::new(file_info(&probe, attrs, SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES).and_then(|i| raw_icon(i.hIcon))?);
        self.icons.lock().unwrap().insert(key, raw.clone());
        Some(raw)
    }
}

/// The icon of a real, local folder (its own icon: Desktop, Downloads…).
fn path_icon(path: &str) -> Option<RawIcon> {
    file_info(path, 0, SHGFI_ICON | SHGFI_SMALLICON).and_then(|i| raw_icon(i.hIcon))
}

/// The Home page's icons (48 px): a drive's own (local drives: they're asked, so for a thread),
/// or the stock one for its kind (network and DVD drives, which can take long to answer).
pub fn drive_big_icon(root: &str) -> Option<RawIcon> {
    let kind = drive_type(root);
    if kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE {
        if let Some(i) = file_info(root, 0, SHGFI_SYSICONINDEX).and_then(|i| icon_at(i.iIcon, 2)) {
            return Some(i);
        }
    }
    let id = match kind {
        DRIVE_REMOVABLE => SIID_DRIVEREMOVE,
        DRIVE_REMOTE => SIID_DRIVENET,
        DRIVE_CDROM => SIID_DRIVECD,
        DRIVE_RAMDISK => SIID_DRIVERAM,
        _ => SIID_DRIVEFIXED,
    };
    stock_big(id)
}

/// Home's 48 px icons for what's on the network: a drive that isn't connected, a share.
pub fn offline_drive_big_icon() -> Option<RawIcon> {
    stock_big(SIID_DRIVENETDISABLED)
}

pub fn share_big_icon() -> Option<RawIcon> {
    stock_big(SIID_SERVERSHARE)
}

fn stock_big(id: SHSTOCKICONID) -> Option<RawIcon> {
    let mut info: SHSTOCKICONINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
    if unsafe { SHGetStockIconInfo(id, SHGSI_SYSICONINDEX, &mut info) } != 0 {
        return None;
    }
    icon_at(info.iSysImageIndex, 2)
}

/// A folder's own icon, 48 px (it touches the disk: for a thread).
pub fn folder_big_icon(path: &str) -> Option<RawIcon> {
    file_info(path, 0, SHGFI_SYSICONINDEX).and_then(|i| icon_at(i.iIcon, 2))
}

/// The sidebar's Home: Windows' "This PC" computer.
pub fn home_icon() -> Option<RawIcon> {
    stock_icon(SIID_DESKTOPPC)
}

fn stock_icon(id: SHSTOCKICONID) -> Option<RawIcon> {
    let mut info: SHSTOCKICONINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
    if unsafe { SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_SMALLICON, &mut info) } != 0 {
        return None;
    }
    raw_icon(info.hIcon)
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
    pub icon: Option<RawIcon>,
    /// how full the drive is (0..1), for a drive whose space is known
    pub used: Option<f32>,
    /// a USB stick, card, outside disk or DVD: it can be ejected
    pub eject: bool,
    /// a network drive Windows remembers but isn't connected to (opening it connects it)
    pub offline: bool,
}

impl Place {
    fn folder(label: String, path: String, full: bool) -> Place {
        Place { label, icon: if full { path_icon(&path) } else { None }, path, used: None, eject: false, offline: false }
    }
}

/// What kind of drive "E:\" is (Windows' DRIVE_ numbers: 2 removable, 3 fixed, 4 network, 5 DVD).
pub fn drive_type(root: &str) -> u32 {
    unsafe { GetDriveTypeW(wide(root).as_ptr()) }
}

pub fn home() -> String {
    known_folder(&FOLDERID_Profile).unwrap_or_else(|| std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into()))
}

const PLACES: [(&str, &GUID); 7] = [
    ("Home", &FOLDERID_Profile),
    ("Desktop", &FOLDERID_Desktop),
    ("Documents", &FOLDERID_Documents),
    ("Downloads", &FOLDERID_Downloads),
    ("Pictures", &FOLDERID_Pictures),
    ("Music", &FOLDERID_Music),
    ("Videos", &FOLDERID_Videos),
];

/// Home and the user's special folders. `full` also checks they exist and reads their icons
/// (both touch the disk: for a background thread).
pub fn places(full: bool) -> Vec<Place> {
    PLACES
        .iter()
        .filter_map(|(label, id)| known_folder(id).map(|path| (label, path)))
        .filter(|(_, path)| !full || std::path::Path::new(path).is_dir())
        // your user folder by its name ("Home" is the Home page now, as in Explorer)
        .map(|(label, path)| (if *label == "Home" { crate::folder::display_name(&path) } else { label.to_string() }, path))
        .map(|(label, path)| Place::folder(label, path, full))
        .collect()
}

// GetDriveTypeW's answers
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

/// The drives, as "Local Disk (C:)". `full` reads their names and icons: a sleeping disk can
/// take seconds to answer, so that's for a background thread. Names are never asked of
/// network or CD drives (those can take far longer). With `full`, a mapped network drive is
/// named after its share ("media (\\nas) (Z:)"), and the ones Windows remembers but can't
/// reach right now are there too, marked offline (Windows' own lists: the network isn't asked).
pub fn drives(full: bool) -> Vec<Place> {
    let mask = unsafe { GetLogicalDrives() };
    let mut v = vec![];
    let remembered = if full { crate::network::remembered() } else { vec![] };
    for i in 0..26u32 {
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        if mask & (1 << i) == 0 {
            // a mapping Windows keeps for when the share is back (Explorer shows it with a red cross)
            if let Some(m) = remembered.iter().find(|m| m.letter == letter) {
                let icon = if full { stock_icon(SIID_DRIVENETDISABLED) } else { None };
                v.push(Place { label: crate::network::drive_label(letter, &m.remote), path: root, icon, used: None, eject: false, offline: true });
            }
            continue;
        }
        let kind = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
        if kind == DRIVE_REMOTE && full {
            let (label, offline) = match crate::network::connection(letter) {
                Some((remote, on)) => (crate::network::drive_label(letter, &remote), !on),
                None => (format!("Network Drive ({letter}:)"), false),
            };
            let icon = stock_icon(if offline { SIID_DRIVENETDISABLED } else { SIID_DRIVENET });
            v.push(Place { label, path: root, icon, used: None, eject: false, offline });
            continue;
        }
        let (fallback, icon) = match kind {
            DRIVE_REMOVABLE => ("USB Drive", SIID_DRIVEREMOVE),
            DRIVE_REMOTE => ("Network Drive", SIID_DRIVENET),
            DRIVE_CDROM => ("DVD Drive", SIID_DRIVECD),
            DRIVE_RAMDISK => ("RAM Disk", SIID_DRIVERAM),
            _ => ("Local Disk", SIID_DRIVEFIXED),
        };
        let mut label = String::new();
        if full && (kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE) {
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
        // how full: local drives only (a network drive could take a while to answer)
        let used = if full && (kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE) { disk_space(&root).and_then(used_of) } else { None };
        let eject = full && kind != DRIVE_REMOTE && crate::drives::can_eject(&root, kind);
        v.push(Place { label: format!("{label} ({letter}:)"), path: root, icon: if full { stock_icon(icon) } else { None }, used, eject, offline: false });
    }
    v
}

/// Your Network Shortcuts folder (where Explorer keeps network locations): in your roaming
/// app data (where Burrow keeps its settings too), else wherever Windows says.
pub fn net_hood() -> Option<String> {
    std::env::var("APPDATA")
        .ok()
        .map(|a| format!("{a}\\Microsoft\\Windows\\Network Shortcuts"))
        .filter(|p| std::path::Path::new(p).is_dir())
        .or_else(|| known_folder(&FOLDERID_NetHood))
}

/// Your network locations (Explorer's "Add a network location"), with the share icon.
/// Reads only small files on your disk: the shares themselves aren't asked.
pub fn network_places(full: bool) -> Vec<Place> {
    crate::network::locations()
        .into_iter()
        .map(|(label, path)| Place { label, path, icon: if full { stock_icon(SIID_SERVERSHARE) } else { None }, used: None, eject: false, offline: false })
        .collect()
}

// folders cloud services make in your home when Windows doesn't list them as sync roots
const COMMON_CLOUD: [(&str, &str); 9] = [
    ("iCloud Drive", "iCloudDrive"), ("Dropbox", "Dropbox"), ("Google Drive", "Google Drive"), ("Google Drive", "My Drive"),
    ("Box", "Box"), ("MEGA", "MEGA"), ("pCloud", "pCloud Drive"), ("Nextcloud", "Nextcloud"), ("Sync", "Sync"),
];

/// Folders a cloud service keeps in sync (OneDrive, iCloud, Dropbox, Google Drive, Box…):
/// Windows' sync roots, the cloud folders services pin to Explorer's navigation pane, Google
/// Drive's own drive, Dropbox's saved place, OneDrive's environment variables, then the usual
/// folder names in your home. Only yours, only folders that are there; `full` reads icons.
pub fn cloud_folders(full: bool) -> Vec<Place> {
    let home = home();
    let home_l = home.to_lowercase();
    let users_l = home_l.rsplit_once('\\').map(|(u, _)| u.to_string()).unwrap_or_default();
    let mut roots = sync_roots();
    roots.extend(pinned_folders());
    roots.sort_by_key(|(name, _)| name.to_lowercase());
    roots.extend(google_drive());
    roots.extend(dropbox());
    if let Some(p) = known_folder(&FOLDERID_SkyDrive) {
        roots.push(("OneDrive".into(), p));
    }
    for (var, name) in [("OneDriveCommercial", "OneDrive - Work"), ("OneDriveConsumer", "OneDrive"), ("OneDrive", "OneDrive")] {
        if let Ok(p) = std::env::var(var) {
            roots.push((name.into(), p));
        }
    }
    for (name, dir) in COMMON_CLOUD {
        roots.push((name.into(), format!("{home}\\{dir}")));
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for (label, path) in roots {
        let path = crate::folder::normalize(&path);
        let key = path.to_lowercase();
        // another user's sync root
        if key.starts_with(&format!("{users_l}\\")) && !(key == home_l || key.starts_with(&format!("{home_l}\\"))) {
            continue;
        }
        if path.is_empty() || seen.contains(&key) || !std::path::Path::new(&path).is_dir() {
            continue;
        }
        seen.insert(key);
        out.push(Place::folder(label, path, full));
    }
    out
}

/// The folders cloud services pin to Explorer's navigation pane (iCloud, Dropbox, Box, Google
/// Drive and others register one there): (name, folder), yours only.
fn pinned_folders() -> Vec<(String, String)> {
    use windows_sys::Win32::System::Registry::*;
    let mut out = vec![];
    let open = |parent: HKEY, name: &str| -> Option<HKEY> {
        let mut k: HKEY = null_mut();
        (unsafe { RegOpenKeyExW(parent, wide(name).as_ptr(), 0, KEY_READ, &mut k) } == 0).then_some(k)
    };
    let Some(ns) = open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace") else { return out };
    for i in 0.. {
        let mut buf = [0u16; 256];
        let mut n = buf.len() as u32;
        if unsafe { RegEnumKeyExW(ns, i, buf.as_mut_ptr(), &mut n, null(), null_mut(), null_mut(), null_mut()) } != 0 {
            break;
        }
        let clsid = String::from_utf16_lossy(&buf[..n as usize]);
        let Some(ck) = open(HKEY_CURRENT_USER, &format!(r"Software\Classes\CLSID\{clsid}")) else { continue };
        // shown in Explorer's navigation pane (left out when a service turned it off)
        let pinned = reg_dword(ck, "System.IsPinnedToNameSpaceTree").is_none_or(|v| v != 0);
        let name = reg_text(ck, "").map(|s| indirect(&s)).unwrap_or_default();
        let path = open(ck, r"Instance\InitPropertyBag").and_then(|bag| {
            let p = reg_text(bag, "TargetFolderPath").map(|p| expand(&p)).or_else(|| {
                reg_text(bag, "TargetKnownFolder").and_then(|g| guid_of(&g)).and_then(|g| known_folder(&g))
            });
            unsafe { RegCloseKey(bag) };
            p
        });
        unsafe { RegCloseKey(ck) };
        if let (true, Some(path)) = (pinned && !name.is_empty(), path) {
            out.push((name, path));
        }
    }
    unsafe { RegCloseKey(ns) };
    out
}

/// Google Drive for desktop's own drive (a drive named "Google Drive"): its My Drive folder.
fn google_drive() -> Vec<(String, String)> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = vec![];
    for i in 2..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        if drive_type(&root) != DRIVE_FIXED {
            continue;
        }
        let mut buf = [0u16; 261];
        let ok = unsafe { GetVolumeInformationW(wide(&root).as_ptr(), buf.as_mut_ptr(), buf.len() as u32, null_mut(), null_mut(), null_mut(), null_mut(), 0) };
        if ok != 0 && from_buf(&buf).eq_ignore_ascii_case("Google Drive") {
            let mine = format!("{root}My Drive");
            out.push(("Google Drive".into(), if std::path::Path::new(&mine).is_dir() { mine } else { root }));
        }
    }
    out
}

/// Dropbox's folders, wherever you put them (its info.json: personal, then business).
fn dropbox() -> Vec<(String, String)> {
    let mut out = vec![];
    for var in ["LOCALAPPDATA", "APPDATA"] {
        let Ok(base) = std::env::var(var) else { continue };
        let Ok(text) = std::fs::read_to_string(format!("{base}\\Dropbox\\info.json")) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        for (key, name) in [("personal", "Dropbox"), ("business", "Dropbox (Business)")] {
            if let Some(p) = v.get(key).and_then(|a| a.get("path")).and_then(|p| p.as_str()) {
                out.push((name.to_string(), p.to_string()));
            }
        }
    }
    out
}

fn reg_dword(key: windows_sys::Win32::System::Registry::HKEY, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_DWORD};
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe { RegGetValueW(key, null(), wide(value).as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut _, &mut len) };
    (r == 0).then_some(v)
}

/// "%USERPROFILE%\x" with the variables filled in.
fn expand(s: &str) -> String {
    crate::folder::expand_vars(s, |n| std::env::var(n).ok())
}

/// "{a52bba46-e9e1-435f-b3d9-28daa648c0f6}" as a GUID.
fn guid_of(s: &str) -> Option<GUID> {
    let h: String = s.trim().trim_start_matches('{').trim_end_matches('}').split('-').collect();
    (h.len() == 32).then(|| u128::from_str_radix(&h, 16).ok().map(GUID::from_u128)).flatten()
}

/// Windows' cloud sync roots: (the service's name, the folder).
fn sync_roots() -> Vec<(String, String)> {
    use windows_sys::Win32::System::Registry::*;
    let mut roots = vec![];
    let open = |parent: HKEY, name: &str| -> Option<HKEY> {
        let mut k: HKEY = null_mut();
        (unsafe { RegOpenKeyExW(parent, wide(name).as_ptr(), 0, KEY_READ, &mut k) } == 0).then_some(k)
    };
    let Some(base) = open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager") else { return roots };
    for i in 0.. {
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        if unsafe { RegEnumKeyExW(base, i, buf.as_mut_ptr(), &mut n, null(), null_mut(), null_mut(), null_mut()) } != 0 {
            break;
        }
        let sub = String::from_utf16_lossy(&buf[..n as usize]);
        let Some(sk) = open(base, &sub) else { continue };
        let mut label = reg_text(sk, "DisplayNameResource").map(|s| indirect(&s)).unwrap_or_default();
        if label.is_empty() {
            label = sub.split('!').next().unwrap_or("").to_string();
        }
        if let Some(uk) = open(sk, "UserSyncRoots") {
            for j in 0.. {
                let mut name = [0u16; 512];
                let mut nl = name.len() as u32;
                let mut data = vec![0u16; 1024];
                let mut dl = (data.len() * 2) as u32;
                let mut ty = 0u32;
                let r = unsafe { RegEnumValueW(uk, j, name.as_mut_ptr(), &mut nl, null(), &mut ty, data.as_mut_ptr() as *mut u8, &mut dl) };
                if r != 0 {
                    break;
                }
                if ty == REG_SZ || ty == REG_EXPAND_SZ {
                    roots.push((label.clone(), from_buf(&data)));
                }
            }
            unsafe { RegCloseKey(uk) };
        }
        unsafe { RegCloseKey(sk) };
    }
    unsafe { RegCloseKey(base) };
    roots
}

fn reg_text(key: windows_sys::Win32::System::Registry::HKEY, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(key, null(), wide(value).as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut len) };
    (r == 0).then(|| from_buf(&buf))
}

/// "@C:\…\x.dll,-101" names, read from where they point.
fn indirect(s: &str) -> String {
    if !s.starts_with('@') {
        return s.to_string();
    }
    let mut buf = [0u16; 512];
    let r = unsafe { SHLoadIndirectString(wide(s).as_ptr(), buf.as_mut_ptr(), buf.len() as u32, null_mut()) };
    if r == 0 { from_buf(&buf) } else { String::new() }
}

/// The shared folders of a computer on the network (\\name): the ones you can open, not the
/// hidden admin shares (C$…). Waits on the network: for a background thread.
pub fn shares(server: &str) -> Result<Vec<String>, String> {
    use windows_sys::Win32::NetworkManagement::NetManagement::NetApiBufferFree;
    let mut buf: *mut u8 = null_mut();
    let (mut read, mut total) = (0u32, 0u32);
    let r = unsafe { NetShareEnum(wide(server).as_ptr(), 1, &mut buf, u32::MAX, &mut read, &mut total, null_mut()) };
    if r != 0 {
        return Err(os_message(r));
    }
    let mut names = vec![];
    unsafe {
        let infos = std::slice::from_raw_parts(buf as *const SHARE_INFO_1, read as usize);
        for i in infos {
            // disk shares only (no printers, no IPC$), and not the hidden ones
            if i.shi1_type & 0xFF == STYPE_DISKTREE && i.shi1_type & STYPE_SPECIAL == 0 {
                let name = from_wide(i.shi1_netname);
                if !name.ends_with('$') {
                    names.push(name);
                }
            }
        }
        NetApiBufferFree(buf as *const _);
    }
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

/// The network icon, for computers in the sidebar.
pub fn network_icon() -> Option<RawIcon> {
    stock_icon(SIID_SERVER)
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

/// A shell verb on a path ("properties", "explore"…).
fn verb(path: &str, verb: &str, mask: u32) -> bool {
    let (file, verb) = (wide(path), wide(verb));
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = mask;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.nShow = SW_SHOWNORMAL;
    unsafe { ShellExecuteExW(&mut sei) != 0 }
}

/// Windows' Properties window for a file or folder.
pub fn properties(path: &str) {
    verb(path, "properties", SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI);
}

/// Windows' own "Open with" chooser (on a thread of its own: it's modal).
pub fn open_with(path: &str) {
    let path = path.to_string();
    std::thread::spawn(move || {
        init_com();
        let file = wide(&path);
        let info = OPENASINFO { pcszFile: file.as_ptr(), pcszClass: null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC };
        let hr = unsafe { SHOpenWithDialog(null_mut(), &info) };
        // 0: opened; 0x800704C7: cancelled; anything else: the old way, as a last resort
        if hr != 0 && hr != 0x800704C7u32 as i32 {
            let _ = std::process::Command::new("rundll32.exe").arg(format!("shell32.dll,OpenAs_RunDLL {path}")).spawn();
        }
    });
}

/// Explorer, showing an item selected in its folder, or a folder itself.
pub fn show_in_explorer(path: &str, select: bool) {
    if select {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn();
    } else if !verb(path, "explore", SEE_MASK_FLAG_NO_UI) {
        // Explorer's own "explore" verb: plain "explorer.exe <folder>" follows the folder's
        // default verb, which opens Burrow again when Burrow is the default folder app
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
}

/// Windows Terminal in a folder, else PowerShell.
pub fn open_terminal(path: &str) {
    use std::os::windows::process::CommandExt;
    // wt.exe is an app execution alias: spawning it fails cleanly when it isn't installed
    if std::process::Command::new("wt.exe").args(["-d", path]).spawn().is_ok() {
        return;
    }
    let _ = std::process::Command::new("powershell.exe").arg("-NoExit").current_dir(path).creation_flags(0x10).spawn(); // a console of its own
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

/// How dates are written (`date_format`, the Python app's setting: a strftime pattern).
static DATE_FORMAT: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Set at start and from the palette; the default is "2026-12-07 16:45".
pub fn set_date_format(pattern: &str) {
    *DATE_FORMAT.write().unwrap() = pattern.to_string();
}

/// A strftime pattern filled in (%Y %y %m %d %H %I %M %S %p %b %B %a %A %%; anything else
/// as written).
pub fn strftime(pattern: &str, y: u16, mo: u16, d: u16, h: u16, mi: u16, s: u16, weekday: u16) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let month = MONTHS[(mo.clamp(1, 12) - 1) as usize];
    let day = DAYS[(weekday % 7) as usize];
    let mut out = String::with_capacity(20);
    let mut it = pattern.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('Y') => out += &format!("{y:04}"),
            Some('y') => out += &format!("{:02}", y % 100),
            Some('m') => out += &format!("{mo:02}"),
            Some('d') => out += &format!("{d:02}"),
            Some('H') => out += &format!("{h:02}"),
            Some('I') => out += &format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 }),
            Some('M') => out += &format!("{mi:02}"),
            Some('S') => out += &format!("{s:02}"),
            Some('p') => out += if h < 12 { "AM" } else { "PM" },
            Some('b') => out += &month[..3],
            Some('B') => out += month,
            Some('a') => out += &day[..3],
            Some('A') => out += day,
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

/// A date in local time (daylight saving as it was on that date), from Unix seconds, written
/// as `date_format` says.
pub fn local_time(unix: f64) -> String {
    let guard = DATE_FORMAT.read().unwrap();
    let pattern = if guard.is_empty() { "%Y-%m-%d %H:%M" } else { guard.as_str() };
    local_time_as(unix, pattern)
}

/// A time written with this strftime pattern.
pub fn local_time_as(unix: f64, pattern: &str) -> String {
    use windows_sys::Win32::System::Time::*;
    let ft = (unix * 1e7) as i64 + 116_444_736_000_000_000;
    if ft <= 0 || unix == 0.0 {
        // no time at all (inside an archive, a network computer's shares): blank, not 1970
        return String::new();
    }
    let ft = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0 {
            return String::new();
        }
        strftime(pattern, local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond, local.wDayOfWeek)
    }
}

/// A time's day in local time (as the date columns show it), counted from 1970; None for no
/// time at all.
pub fn local_day(unix: f64) -> Option<i64> {
    use windows_sys::Win32::System::Time::*;
    let ft = (unix * 1e7) as i64 + 116_444_736_000_000_000;
    if ft <= 0 || unix == 0.0 {
        return None;
    }
    let ft = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        let mut out: FILETIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0 || SystemTimeToFileTime(&local, &mut out) == 0 {
            return None;
        }
        let ticks = ((out.dwHighDateTime as i64) << 32 | out.dwLowDateTime as i64) - 116_444_736_000_000_000;
        Some(ticks.div_euclid(864_000_000_000))
    }
}

/// Today, and the day weeks start on in Windows' region settings.
pub fn calendar() -> crate::group::Calendar {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoEx(name: *const u16, kind: u32, out: *mut u16, len: i32) -> i32;
    }
    const LOCALE_IFIRSTDAYOFWEEK: u32 = 0x100C; // "0" Monday … "6" Sunday
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or_default();
    let mut buf = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(null(), LOCALE_IFIRSTDAYOFWEEK, buf.as_mut_ptr(), buf.len() as i32) };
    let week_start = if n > 0 && (48..55).contains(&buf[0]) { buf[0] as i64 - 48 } else { 0 };
    crate::group::Calendar { today: local_day(now).unwrap_or_default(), week_start }
}

/// How wide each name is drawn in the list (logical pixels, the list's 12 px Segoe UI
/// Variable), measured by Windows. Says whether a click lands on a name or beside it.
pub fn name_widths<'a>(names: impl Iterator<Item = &'a str>) -> Vec<f32> {
    const SCALE: i32 = 4; // measured at 4x for sub-pixel precision
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfHeight = -12 * SCALE;
        lf.lfWeight = 400;
        for (i, c) in "Segoe UI Variable Text".encode_utf16().enumerate() {
            lf.lfFaceName[i] = c;
        }
        let font = CreateFontIndirectW(&lf);
        let old = SelectObject(dc, font);
        let widths = names
            .map(|n| {
                let w: Vec<u16> = n.encode_utf16().collect();
                let mut size: SIZE = std::mem::zeroed();
                GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut size);
                size.cx as f32 / SCALE as f32
            })
            .collect();
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
        widths
    }
}

/// Free and total bytes on the drive holding `path` (may wait on a network drive).
/// (free, total) as how full: 0..1.
pub fn used_of((free, total): (u64, u64)) -> Option<f32> {
    (total > 0).then(|| (1.0 - free as f64 / total as f64) as f32)
}

pub fn disk_space(path: &str) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut free, &mut total, null_mut()) };
    (ok != 0).then_some((free, total))
}

/// Where a program is installed, from Windows' "App Paths" (yours, then everyone's).
pub fn app_path(exe: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key = wide(&format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}"));
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(hive, key.as_ptr(), null(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut len) };
        if r == 0 {
            let s = from_buf(&buf);
            let s = s.trim_matches('"').to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod date_tests {
    use super::strftime;

    #[test]
    fn the_python_apps_date_formats() {
        let f = |p: &str| strftime(p, 2026, 3, 7, 15, 4, 9, 6);
        assert_eq!(f("%Y-%m-%d %H:%M"), "2026-03-07 15:04");
        assert_eq!(f("%d/%m/%Y %H:%M"), "07/03/2026 15:04");
        assert_eq!(f("%m/%d/%Y %I:%M %p"), "03/07/2026 03:04 PM");
        assert_eq!(f("%d %b %Y %H:%M"), "07 Mar 2026 15:04");
        assert_eq!(f("%Y-%m-%d %H:%M:%S"), "2026-03-07 15:04:09");
        assert_eq!(strftime("%I %p %a %%%q", 2026, 1, 1, 0, 0, 0, 4), "12 AM Thu %%q");
    }
}

/// The symbol font the window's buttons are drawn with: Windows 11's "Segoe Fluent Icons", or
/// on Windows 10 (where it isn't, and its symbols would show as boxes) "Segoe MDL2 Assets",
/// which has the same symbols at the same places.
pub fn icon_font() -> &'static str {
    let fonts = std::env::var("WINDIR").map(|w| format!(r"{w}\Fonts")).unwrap_or_else(|_| r"C:\Windows\Fonts".into());
    let user = std::env::var("LOCALAPPDATA").map(|l| format!(r"{l}\Microsoft\Windows\Fonts\SegoeIcons.ttf")).unwrap_or_default();
    if std::path::Path::new(&format!(r"{fonts}\SegoeIcons.ttf")).exists() || (!user.is_empty() && std::path::Path::new(&user).exists()) {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}
