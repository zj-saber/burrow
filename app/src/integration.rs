//! Windows integration (Tools ▸ Open folders in Burrow, Tools ▸ Win+E opens Burrow): the same
//! per-user registry entries as the Python app (burrow/integration.py), so either Burrow can
//! turn them off again. Yours only (HKCU), and fully undone when turned off.
//!
//! - Folders and drives get a default "Open in Burrow" verb: a folder opened anywhere that
//!   goes through Windows (the desktop, Explorer, Run, shortcuts) opens in Burrow, as a tab in
//!   the open window (one window).
//! - This PC's "open new window" command, which is what Win+E starts, points at Burrow.
//!
//! Not from a temporary copy (a zip, %TEMP%): once that's gone, every folder would fail to
//! open. A copy that was moved is followed at start, if Windows still points at the old place.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

use crate::shell::wide;

const VERB: &str = "openinburrow";
const WIN_E_KEY: &str = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
/// Set by the tests: a registry file of their own stands in for yours (never touched).
pub const TEST_HIVE: &str = "BURROW_TEST_HIVE";
/// What Win+E passes: a new tab at the usual place.
pub const NEW_TAB_ARG: &str = "--new-tab";
/// Ready in the background: Windows starts Burrow with this, hidden in the tray.
pub const BACKGROUND_ARG: &str = "--background";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Where the entries go: your registry, or the tests' file.
pub(crate) struct Base(HKEY, bool);

impl Base {
    pub(crate) fn open() -> Option<Base> {
        let Some(file) = std::env::var_os(TEST_HIVE) else { return Some(Base(HKEY_CURRENT_USER, false)) };
        let mut h: HKEY = null_mut();
        let ok = unsafe { RegLoadAppKeyW(wide(&file.to_string_lossy()).as_ptr(), &mut h, KEY_ALL_ACCESS, 0, 0) };
        (ok == ERROR_SUCCESS).then_some(Base(h, true))
    }
    pub(crate) fn get(&self, key: &str, name: &str) -> Option<String> {
        let mut buf = vec![0u16; 2048];
        let mut len = (buf.len() * 2) as u32;
        let ok = unsafe {
            RegGetValueW(self.0, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut len)
        };
        (ok == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
    }
    pub(crate) fn set(&self, key: &str, name: &str, value: &str) -> Result<(), String> {
        let mut h: HKEY = null_mut();
        let ok = unsafe { RegCreateKeyExW(self.0, wide(key).as_ptr(), 0, null(), 0, KEY_SET_VALUE, null(), &mut h, null_mut()) };
        if ok != ERROR_SUCCESS {
            return Err(format!("Windows wouldn't let Burrow change {key} ({ok})"));
        }
        let v = wide(value);
        let ok = unsafe { RegSetValueExW(h, wide(name).as_ptr(), 0, REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32) };
        unsafe { RegCloseKey(h) };
        if ok == ERROR_SUCCESS { Ok(()) } else { Err(format!("Windows wouldn't let Burrow change {key} ({ok})")) }
    }
    pub(crate) fn set_dword(&self, key: &str, name: &str, value: u32) {
        let mut h: HKEY = null_mut();
        if unsafe { RegOpenKeyExW(self.0, wide(key).as_ptr(), 0, KEY_SET_VALUE, &mut h) } == ERROR_SUCCESS {
            unsafe { RegSetValueExW(h, wide(name).as_ptr(), 0, REG_DWORD, value.to_le_bytes().as_ptr(), 4) };
            unsafe { RegCloseKey(h) };
        }
    }
    fn delete_value(&self, key: &str, name: &str) {
        unsafe { RegDeleteKeyValueW(self.0, wide(key).as_ptr(), wide(name).as_ptr()) };
    }
    fn delete_tree(&self, key: &str) {
        unsafe { RegDeleteTreeW(self.0, wide(key).as_ptr()) };
        unsafe { RegDeleteKeyW(self.0, wide(key).as_ptr()) };
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        if self.1 {
            unsafe { RegCloseKey(self.0) };
        }
    }
}

fn exe() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()
}

/// Running from a place that won't last (in %TEMP%, or inside a zip)?
fn temporary() -> bool {
    if std::env::var_os(TEST_HIVE).is_some() {
        return false;
    }
    let here = exe().to_lowercase();
    let tmp = std::env::temp_dir().to_string_lossy().to_lowercase();
    here.starts_with(tmp.trim_end_matches('\\')) || here.contains(".zip\\")
}

const TEMPORARY: &str = "Burrow is running from a temporary place (inside a zip or the Temp folder), so Windows can't be told to open folders with it: once that copy is gone, every folder would fail to open. Unzip Burrow to a folder of its own first, then turn this on there.";

fn notify() {
    if std::env::var_os(TEST_HIVE).is_none() {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
    }
}

/// The command Windows has for opening folders, if it's Burrow's.
pub fn folders_command() -> Option<String> {
    let b = Base::open()?;
    if b.get(r"Software\Classes\Directory\shell", "")? != VERB {
        return None;
    }
    b.get(&format!(r"Software\Classes\Directory\shell\{VERB}\command"), "")
}

/// The command Win+E starts, if it's Burrow's.
pub fn win_e_command() -> Option<String> {
    let b = Base::open()?;
    b.get(&format!(r"{WIN_E_KEY}\shell\opennewwindow\command"), "").filter(|c| c.to_lowercase().contains("burrow"))
}

pub fn set_folders(on: bool) -> Result<(), String> {
    if on && temporary() {
        return Err(TEMPORARY.into());
    }
    let b = Base::open().ok_or("Couldn't open the registry")?;
    let cmd = format!("\"{}\" \"%V\"", exe());
    for class in ["Directory", "Drive"] {
        let base = format!(r"Software\Classes\{class}\shell");
        if on {
            b.set(&format!(r"{base}\{VERB}"), "", "Open in Burrow")?;
            b.set(&format!(r"{base}\{VERB}\command"), "", &cmd)?;
            b.set(&base, "", VERB)?;
        } else {
            if b.get(&base, "").as_deref() == Some(VERB) {
                b.delete_value(&base, "");
            }
            b.delete_tree(&format!(r"{base}\{VERB}"));
        }
    }
    notify();
    Ok(())
}

pub fn set_win_e(on: bool) -> Result<(), String> {
    if on && temporary() {
        return Err(TEMPORARY.into());
    }
    let b = Base::open().ok_or("Couldn't open the registry")?;
    let key = format!(r"{WIN_E_KEY}\shell\opennewwindow\command");
    if on {
        b.set(&key, "", &format!("\"{}\" {NEW_TAB_ARG}", exe()))?;
        b.set(&key, "DelegateExecute", "")?;
    } else {
        b.delete_tree(WIN_E_KEY);
    }
    notify();
    Ok(())
}

/// Does Burrow start with Windows (the Python app's Run entry, "Burrow")?
pub fn starts_with_windows() -> bool {
    Base::open().and_then(|b| b.get(RUN_KEY, "Burrow")).is_some_and(|c| c.to_lowercase().contains("burrow"))
}

/// Burrow starts with Windows, hidden (ready in the background), or not.
pub fn set_start_with_windows(on: bool) -> Result<(), String> {
    let b = Base::open().ok_or("Windows' registry couldn't be opened")?;
    if on {
        if temporary() {
            return Err(TEMPORARY.into());
        }
        b.set(RUN_KEY, "Burrow", &format!("\"{}\" {BACKGROUND_ARG}", exe()))
    } else {
        b.delete_value(RUN_KEY, "Burrow");
        Ok(())
    }
}

/// The program a command starts ("C:\x\Burrow.exe" "%V" → C:\x\Burrow.exe).
fn program(cmd: &str) -> &str {
    match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => cmd.split(' ').next().unwrap_or(""),
    }
}

/// At start (on a thread): if Windows opens folders with a Burrow that isn't there any more
/// (this one was moved), it's pointed here. One that's there (the Python app, say) is left be.
pub fn repair() {
    if temporary() {
        return;
    }
    if folders_command().is_some_and(|c| !std::path::Path::new(program(&c)).exists()) {
        let _ = set_folders(true);
    }
    if win_e_command().is_some_and(|c| !std::path::Path::new(program(&c)).exists()) {
        let _ = set_win_e(true);
    }
}

/// For the probe: the commands Windows has (or "-").
pub fn probe_lines() -> String {
    if std::env::var_os(TEST_HIVE).is_none() {
        return String::new();
    }
    let run = Base::open().and_then(|b| b.get(RUN_KEY, "Burrow"));
    format!("open_folders={}\nwin_e={}\nrun_at_start={}\n", folders_command().unwrap_or("-".into()), win_e_command().unwrap_or("-".into()), run.unwrap_or("-".into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn programs_of_commands() {
        assert_eq!(super::program(r#""C:\Apps\Burrow\Burrow.exe" "%V""#), r"C:\Apps\Burrow\Burrow.exe");
        assert_eq!(super::program(r#""C:\py\pythonw.exe" "C:\b\Burrow.pyw" "%V""#), r"C:\py\pythonw.exe");
        assert_eq!(super::program(r"C:\x\b.exe --new-tab"), r"C:\x\b.exe");
    }
}
