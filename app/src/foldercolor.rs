//! Folder colors that Explorer shows too (the right-click menu's "Folder color"), as the
//! Python app does them: a colored folder .ico (in %LOCALAPPDATA%\Burrow\FolderIcons, shared
//! with the Python app) named in the folder's desktop.ini, desktop.ini made Hidden+System and
//! the folder Read-only (Windows reads desktop.ini only then), and Explorer told. "Default"
//! puts back the folder's own icon (Downloads, Music…), remembered when it was first colored.
//! The list shows the color too: a folder with the Read-only or System mark has its
//! desktop.ini looked at once, on a thread of its own (never while the list is drawn; a slow
//! disk or a cloud folder can't hold the window up), and the rows are drawn again if any
//! has a color. What was read is remembered until F5 or a color is changed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, INVALID_FILE_ATTRIBUTES};
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHGetSetFolderCustomSettings, SHCNE_UPDATEDIR, SHCNE_UPDATEITEM, SHCNF_PATHW, SHFOLDERCUSTOMSETTINGS};

use crate::folderpaint::{self as paint, COLORS};
use crate::shell::{wide, IconSize};

pub fn icon_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(crate::shell::home()));
    base.join("Burrow").join("FolderIcons")
}

/// A color's .ico, made the first time it's needed.
fn icon_path(i: usize) -> std::io::Result<PathBuf> {
    let dir = icon_dir();
    let path = dir.join(format!("{}.ico", COLORS[i].0.to_lowercase()));
    if !path.exists() {
        std::fs::create_dir_all(&dir)?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, paint::ico(COLORS[i].1))?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(path)
}

thread_local! {
    /// each folder's color as last read, and the round (F5 starts a new one) it was read in
    static KNOWN: RefCell<HashMap<String, (Option<usize>, u32)>> = RefCell::new(HashMap::new());
    static ROUND: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// folders whose desktop.ini is still to be read (by `read_later`)
    static ASK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static PICTURES: RefCell<HashMap<(usize, u32), Image>> = RefCell::new(HashMap::new());
}

fn read_ini(folder: &str) -> Option<String> {
    std::fs::read(std::path::Path::new(folder).join("desktop.ini")).ok().map(|d| paint::decode(&d))
}

/// The color Burrow (or the Python app) gave a folder; `attrs` are its attribute bits from
/// the listing (only Read-only or System folders can have one, so others cost nothing).
pub fn color_of(folder: &str, attrs: u32) -> Option<usize> {
    // offline or only in the cloud (OneDrive…): reading would fetch it; leave it be
    const CLOUD: u32 = 0x1000 | 0x40000 | 0x400000;
    if crate::LITE || attrs & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM) == 0 || attrs & CLOUD != 0 || folder.starts_with(r"\\") {
        return None;
    }
    let key = folder.to_lowercase();
    let round = ROUND.get();
    let known = KNOWN.with_borrow(|k| k.get(&key).copied());
    if let Some((c, r)) = known {
        if r == round {
            return c;
        }
    }
    // read (again) on a thread; meanwhile what was known shows, so nothing flickers
    let shown = known.and_then(|(c, _)| c);
    KNOWN.with_borrow_mut(|k| k.insert(key, (shown, round)));
    let first = ASK.with_borrow_mut(|a| {
        a.push(folder.to_string());
        a.len() == 1
    });
    if first {
        slint::Timer::single_shot(std::time::Duration::ZERO, read_later);
    }
    shown
}

/// The folders asked about are read on a thread; if any color changed, the rows are drawn again.
fn read_later() {
    let folders = ASK.with_borrow_mut(std::mem::take);
    if folders.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let ours = icon_dir().to_string_lossy().into_owned();
        let found: Vec<(String, Option<usize>)> = folders.into_iter().map(|f| (f.to_lowercase(), read_ini(&f).and_then(|t| paint::color_in(&t, &ours)))).collect();
        let _ = slint::invoke_from_event_loop(move || {
            let round = ROUND.get();
            let changed = KNOWN.with_borrow_mut(|k| {
                let mut changed = false;
                for (f, c) in found {
                    let before = k.insert(f, (c, round)).and_then(|(c, _)| c);
                    changed |= before != c;
                }
                changed
            });
            if changed {
                crate::with(|s, ui| {
                    crate::redraw_rows(s, ui);
                    crate::probe(s, ui);
                });
            }
        });
    });
}

/// The color right now, read at once (the menu's tick for one folder).
pub fn color_now(folder: &str) -> Option<usize> {
    read_ini(folder).and_then(|t| paint::color_in(&t, &icon_dir().to_string_lossy()))
}

/// The colored folder for the list, at `size`.
pub fn image(i: usize, size: IconSize) -> Image {
    let px = match size {
        IconSize::Small => 32,
        IconSize::Large => 64,
        IconSize::Huge => 96,
        IconSize::Jumbo => 256,
    };
    if let Some(img) = PICTURES.with_borrow(|p| p.get(&(i, px)).cloned()) {
        return img;
    }
    let rgba = paint::render(px, COLORS[i].1);
    let img = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, px, px));
    PICTURES.with_borrow_mut(|p| p.insert((i, px), img.clone()));
    img
}

pub fn attrs(path: &str) -> u32 {
    let a = unsafe { GetFileAttributesW(wide(path).as_ptr()) };
    if a == INVALID_FILE_ATTRIBUTES { 0 } else { a }
}

fn set_attrs(path: &str, a: u32) {
    unsafe { SetFileAttributesW(wide(path).as_ptr(), if a == 0 { FILE_ATTRIBUTE_NORMAL } else { a }) };
}

/// "C:\x\y.dll,-184" → ("C:\x\y.dll", -184), %variables% filled in.
fn split_icon(res: &str) -> (String, i32) {
    let expand = |p: &str| {
        let p = p.trim().trim_matches('"');
        let mut out = String::new();
        let mut rest = p;
        while let Some(a) = rest.find('%') {
            let Some(b) = rest[a + 1..].find('%') else { break };
            out.push_str(&rest[..a]);
            let name = &rest[a + 1..a + 1 + b];
            out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
            rest = &rest[a + 2 + b..];
        }
        out + rest
    };
    match res.rsplit_once(',') {
        Some((p, i)) if i.trim().parse::<i32>().is_ok() => (expand(p), i.trim().parse().unwrap_or(0)),
        _ => (expand(res), 0),
    }
}

/// Windows' own way (its folder Properties dialog's): Explorer shows the new icon at once.
fn api_set_icon(folder: &str, file: &str, index: i32) {
    let mut name = wide(file);
    let mut fcs: SHFOLDERCUSTOMSETTINGS = unsafe { std::mem::zeroed() };
    fcs.dwSize = size_of::<SHFOLDERCUSTOMSETTINGS>() as u32;
    fcs.dwMask = 0x10; // FCSM_ICONFILE
    fcs.pszIconFile = name.as_mut_ptr();
    fcs.iIconIndex = index;
    unsafe { SHGetSetFolderCustomSettings(&mut fcs, wide(folder).as_ptr(), 0x2) }; // FCS_FORCEWRITE
}

fn notify(folder: &str) {
    let f = wide(folder);
    let parent = std::path::Path::new(folder.trim_end_matches('\\')).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| folder.to_string());
    let p = wide(&parent);
    unsafe {
        SHChangeNotify(SHCNE_UPDATEITEM as i32, SHCNF_PATHW, f.as_ptr().cast(), std::ptr::null());
        SHChangeNotify(SHCNE_UPDATEDIR as i32, SHCNF_PATHW, p.as_ptr().cast(), std::ptr::null());
    }
}

/// Colors a folder (an index in COLORS) or, with None, gives it back its own icon.
pub fn set_color(folder: &str, color: Option<usize>) -> Result<(), String> {
    let folder = folder.trim_end_matches('\\');
    let ini = format!(r"{folder}\desktop.ini");
    let fail = |e: std::io::Error| format!("{}: {e}", crate::fileops::file_name(folder));
    let text = read_ini(folder).unwrap_or_default();
    let ours = icon_dir().to_string_lossy().into_owned();
    let icon = match color {
        Some(i) => Some(icon_path(i).map_err(fail)?.to_string_lossy().into_owned()),
        None => None,
    };
    let text = paint::recolor(&text, icon.as_deref(), &ours);
    let exists = std::path::Path::new(&ini).exists();
    if exists {
        set_attrs(&ini, FILE_ATTRIBUTE_NORMAL); // a Hidden+System file can't be written over
    }
    if paint::has_content(&text) {
        std::fs::write(&ini, paint::encode(&text)).map_err(fail)?;
        set_attrs(&ini, FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
        let a = attrs(folder);
        if a & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM) == 0 {
            set_attrs(folder, a | FILE_ATTRIBUTE_READONLY);
        }
        if let Some(res) = paint::get(&text, paint::SECTION, "IconResource") {
            let (file, index) = split_icon(&res);
            api_set_icon(folder, &file, index);
        }
    } else if exists {
        std::fs::remove_file(&ini).map_err(fail)?;
    }
    notify(folder);
    let c = color.filter(|_| paint::has_content(&text));
    KNOWN.with_borrow_mut(|k| k.insert(folder.to_lowercase(), (c, ROUND.get())));
    Ok(())
}

/// The colors already known are read again (another app may have changed them).
pub fn forget() {
    ROUND.set(ROUND.get().wrapping_add(1)); // until read again, they show as they were
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_resource_split() {
        assert_eq!(super::split_icon(r"C:\x\red.ico,0"), (r"C:\x\red.ico".to_string(), 0));
        assert_eq!(super::split_icon(r#""C:\a,b\y.dll",-184"#), (r"C:\a,b\y.dll".to_string(), -184));
    }
}
