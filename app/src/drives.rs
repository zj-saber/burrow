//! Drives coming and going, and Eject (as in the Python app: burrow/devwatch.py, eject.py).
//!
//! Windows tells every window when a drive arrives or leaves (WM_DEVICECHANGE): the window's
//! messages are watched for it (no polling), and the drive list is read again on a thread.
//! A USB stick, card, external disk or DVD gets an Eject button in the sidebar: Windows is
//! asked to stop the device, which it refuses while something has files open there.

use std::ptr::{null, null_mut};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

use crate::shell::{self, wide};
use crate::{with, State};

const WM_DEVICECHANGE: u32 = 0x0219;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x2D1400;
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x2D1080;
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x2D4808;
const GUID_DEVINTERFACE_DISK: GUID = GUID::from_u128(0x53f56307_b6bf_11d0_94f2_00a0c91efb8b);
/// buses that mean "plugged in from outside": 1394, USB, SD, MMC
const EXTERNAL_BUS: [u32; 4] = [4, 7, 12, 13];

#[derive(Default)]
pub struct Drives {
    /// how many times the list was read again (for the tests)
    reads: u32,
    /// a burst of messages (a stick has several volumes) makes one read
    timer: slint::Timer,
    /// the window's messages are watched
    watching: bool,
}

/// Starts watching, once the window exists (until then: again a moment later).
pub fn watch() {
    let done = with(|s, ui| {
        if let Some(h) = crate::menu::hwnd(ui) {
            s.drives.watching = unsafe { SetWindowSubclass(h, Some(on_message), 0xB0B0, 0) } != 0;
            crate::network::OWNER.store(h as isize, std::sync::atomic::Ordering::Relaxed);
        }
        s.drives.watching
    });
    if !done {
        slint::Timer::single_shot(std::time::Duration::from_millis(200), watch);
    }
}

unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_DEVICECHANGE && (wp == DBT_DEVICEARRIVAL || wp == DBT_DEVICEREMOVECOMPLETE) {
        // not from inside the window's message handling: a moment later, on the event loop
        let _ = slint::invoke_from_event_loop(|| {
            with(|s, _| s.drives.timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(300), reread))
        });
    }
    unsafe { DefSubclassProc(h, msg, wp, lp) }
}

/// The drive list read again (on a thread: a drive can be slow to answer), with the cloud
/// folders and network locations (a drive mapped or a cloud service's drive came or went).
pub fn reread() {
    std::thread::spawn(|| {
        shell::init_com();
        let drives = shell::drives(true);
        let (cloud, places) = if crate::LITE { (vec![], vec![]) } else { (shell::cloud_folders(true), shell::network_places(true)) };
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                s.drives.reads += 1;
                crate::sidebar::set_drives(s, ui, drives);
                crate::sidebar::set_cloud(s, ui, cloud);
                crate::sidebar::set_net_places(s, ui, places);
                crate::probe(s, ui);
            });
            // a drive came or went: Home shows it
            if with(|s, _| s.folder == crate::home::HOME) {
                crate::refresh();
            }
        });
    });
}

fn open(path: &str, access: u32) -> Option<isize> {
    let h = unsafe { CreateFileW(wide(path).as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
    (h != INVALID_HANDLE_VALUE).then_some(h as isize)
}

fn ioctl(h: isize, code: u32, input: &[u8], output: &mut [u8]) -> bool {
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h as _,
            code,
            if input.is_empty() { null() } else { input.as_ptr().cast() },
            input.len() as u32,
            if output.is_empty() { null_mut() } else { output.as_mut_ptr().cast() },
            output.len() as u32,
            &mut got,
            null_mut(),
        ) != 0
    }
}

/// Can this drive ("E:\") be ejected? A DVD, or a disk on an outside bus. One quick question
/// to the drive (asked on the thread that reads the drive list).
pub fn can_eject(root: &str, drive_type: u32) -> bool {
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_CDROM: u32 = 5;
    if drive_type == DRIVE_CDROM || drive_type == DRIVE_REMOVABLE {
        return true;
    }
    let Some(h) = open(&format!(r"\\.\{}", &root[..2]), 0) else { return false };
    // STORAGE_PROPERTY_QUERY (StorageDeviceProperty, PropertyStandardQuery) → the descriptor's BusType
    let query = [0u8; 12];
    let mut out = [0u8; 1024];
    let ok = ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut out);
    unsafe { CloseHandle(h as _) };
    ok && EXTERNAL_BUS.contains(&u32::from_le_bytes(out[28..32].try_into().unwrap()))
}

/// (type, number) of the disk a drive or device path is on.
fn device_number(path: &str) -> Option<(u32, u32)> {
    let h = open(path, 0)?;
    let mut out = [0u8; 12];
    let ok = ioctl(h, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut out);
    unsafe { CloseHandle(h as _) };
    ok.then(|| (u32::from_le_bytes(out[0..4].try_into().unwrap()), u32::from_le_bytes(out[4..8].try_into().unwrap())))
}

/// The device node of the disk with that number.
fn devinst_for(number: (u32, u32)) -> Option<u32> {
    unsafe {
        let set = SetupDiGetClassDevsW(&GUID_DEVINTERFACE_DISK, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set as isize == -1 {
            return None;
        }
        let mut found = None;
        for i in 0.. {
            let mut ifd: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            ifd.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), &GUID_DEVINTERFACE_DISK, i, &mut ifd) == 0 {
                break;
            }
            let mut need = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &ifd, null_mut(), 0, &mut need, null_mut());
            let mut buf = vec![0u64; (need as usize + 15) / 8];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            let mut dev: SP_DEVINFO_DATA = std::mem::zeroed();
            dev.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &ifd, detail, need, null_mut(), &mut dev) == 0 {
                continue;
            }
            let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let len = (0..).take_while(|&k| *path_ptr.add(k) != 0).count();
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len));
            if device_number(&path) == Some(number) {
                found = Some(dev.DevInst);
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(set);
        found
    }
}

/// Ejects a drive ("E:\"): Ok, or why it couldn't. Takes a second or two: call it on a thread.
pub fn eject(root: &str) -> Result<(), String> {
    let letter = &root[..2];
    if shell::drive_type(root) == 5 {
        // a DVD: the tray opens (or the mounted image goes)
        let h = open(&format!(r"\\.\{letter}"), 0x8000_0000).ok_or("Windows couldn't open the drive.")?;
        let ok = ioctl(h, IOCTL_STORAGE_EJECT_MEDIA, &[], &mut []);
        unsafe { CloseHandle(h as _) };
        return if ok { Ok(()) } else { Err("The disc couldn't be ejected.".into()) };
    }
    let number = device_number(&format!(r"\\.\{letter}")).ok_or("Windows couldn't find this drive.")?;
    let inst = devinst_for(number).ok_or("Windows couldn't find the device for this drive.")?;
    let mut parent = 0u32;
    if unsafe { CM_Get_Parent(&mut parent, inst, 0) } != CR_SUCCESS {
        return Err("Windows couldn't find the device for this drive.".into());
    }
    let mut veto_type = 0;
    let mut rc = 0;
    for _ in 0..3 {
        // Windows sometimes needs a second try
        let mut veto = [0u16; 260];
        veto_type = 0;
        rc = unsafe { CM_Request_Device_EjectW(parent, &mut veto_type, veto.as_mut_ptr(), veto.len() as u32, 0) };
        if rc == CR_SUCCESS && veto_type == 0 {
            return Ok(());
        }
    }
    Err(if veto_type != 0 { "It's in use. Close the files and windows that use it, then try again.".into() } else { format!("Windows couldn't eject it (error {rc}).") })
}

/// The sidebar's Eject button.
pub fn eject_clicked(root: slint::SharedString) {
    let root = root.to_string();
    let name = with(|s, ui| {
        let name = crate::sidebar::drive_label(ui, &root).unwrap_or_else(|| root.clone());
        crate::message(s, ui, format!("Ejecting {name}…"));
        crate::probe(s, ui);
        name
    });
    // leave it first if a tab shows it (a folder open there keeps it busy)
    let left = crate::leave_drive(&root);
    std::thread::spawn(move || {
        if left {
            std::thread::sleep(std::time::Duration::from_millis(600)); // the folder let go
        }
        let r = eject(&root);
        let _ = slint::invoke_from_event_loop(move || {
            with(|s, ui| {
                match r {
                    Ok(()) => crate::message(s, ui, format!("{name} can be removed now")),
                    Err(why) => crate::files::tell(s, ui, "Eject", format!("Couldn't eject {name}"), why),
                }
                crate::probe(s, ui);
            });
            reread();
        });
    });
}

/// Is this the drive Windows runs from? (never offered for formatting)
pub fn is_system(root: &str) -> bool {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    root.get(..2).is_some_and(|d| d.eq_ignore_ascii_case(&sys[..2.min(sys.len())]))
}

/// The sidebar's Format…: Windows' own Format dialog for the drive (it asks before anything is
/// erased). A tab showing the drive leaves it first.
pub fn format(root: String) {
    let Some(letter) = root.chars().next().filter(|c| c.is_ascii_alphabetic()) else { return };
    if is_system(&root) {
        return;
    }
    let owner = with(|_, ui| crate::menu::hwnd(ui).map_or(0, |h| h as isize));
    crate::leave_drive(&root);
    let index = (letter.to_ascii_uppercase() as u8 - b'A') as u32;
    std::thread::spawn(move || {
        use windows_sys::Win32::UI::Shell::{SHFormatDrive, SHFMT_ID_DEFAULT};
        unsafe { SHFormatDrive(owner as _, index, SHFMT_ID_DEFAULT, 0) };
        let _ = slint::invoke_from_event_loop(reread);
    });
}

pub fn probe_lines(s: &State) -> String {
    format!("drive_reads={}\ndrive_watch={}\n", s.drives.reads, s.drives.watching as u8)
}
