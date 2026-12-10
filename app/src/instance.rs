//! One Burrow at a time: a second start hands its folders to the window that's open (each
//! becomes a tab there, and that window comes forward) and ends at once, before it makes a
//! window of its own. The open Burrow listens on a named pipe: one per settings folder, so a
//! test's Burrow and yours never meet. The Python app's `single_instance` turns it off.

use std::io::{Read, Write};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows_sys::Win32::System::Pipes::*;

use crate::shell::wide;

/// Set for a Burrow started by an update: the old one may still be listening as it ends.
pub const NO_HANDOFF: &str = "BURROW_NO_HANDOFF";

fn pipe_name() -> String {
    // the settings folder, hashed (FNV-1a): one pipe per set of settings
    let appdata = std::env::var("APPDATA").unwrap_or_default().to_lowercase();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in appdata.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    // Burrow Lite is an instance of its own (a start of it never opens in a full Burrow)
    format!(r"\\.\pipe\burrow-rs-{}{h:016x}", if crate::LITE { "lite-" } else { "" })
}

/// If a Burrow is open, our folders go to it: true means this one should end now.
pub fn hand_off(paths: &[String]) -> bool {
    if std::env::var_os(NO_HANDOFF).is_some() {
        return false;
    }
    let name = pipe_name();
    for _ in 0..4 {
        match std::fs::OpenOptions::new().write(true).open(&name) {
            Ok(mut pipe) => {
                // the open one may come to the front (Windows asks the starter to allow it)
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY) };
                let msg = serde_json::to_string(paths).unwrap_or_else(|_| "[]".into());
                return pipe.write_all(msg.as_bytes()).is_ok();
            }
            // it's busy with another start: wait for it a moment
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => unsafe {
                WaitNamedPipeW(wide(&name).as_ptr(), 500);
            },
            Err(_) => return false, // nobody listening: we're the first
        }
    }
    false
}

/// The open Burrow: later starts' folders arrive in `arrived` (on the window's thread).
pub fn listen(arrived: fn(Vec<String>)) {
    let name = wide(&pipe_name());
    std::thread::spawn(move || loop {
        let h = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return;
        }
        let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED };
        if connected {
            // read until the starter closes its end (the pipe handle borrowed as a File)
            use std::os::windows::io::FromRawHandle;
            let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(h as _) });
            let mut text = String::new();
            let _ = f.read_to_string(&mut text);
            let paths: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || arrived(paths));
        }
        unsafe {
            DisconnectNamedPipe(h);
            CloseHandle(h);
        }
    });
}

/// Another window (Ctrl+N, "Open in new window"): a Burrow started with this neither hands
/// its folders over nor listens for later starts, and leaves the session (tabs, panes,
/// window place) to the first window, as the Python app's extra windows do.
pub const NEW_WINDOW_ARG: &str = "--new-window";
/// ...where it goes: `--at=x,y,width,height` (physical px), a little below and right of the
/// window it was opened from.
pub const AT_ARG: &str = "--at=";

/// Starts another window showing `paths` (each a tab).
pub fn open_window(paths: &[String], at: Option<[i32; 4]>) -> std::io::Result<()> {
    let mut c = std::process::Command::new(std::env::current_exe()?);
    c.arg(NEW_WINDOW_ARG);
    if let Some([x, y, w, h]) = at {
        c.arg(format!("{AT_ARG}{x},{y},{w},{h}"));
    }
    c.args(paths);
    // the new window may come to the front (it's ours, started by the window in front)
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY) };
    c.spawn().map(|_| ())
}

/// `--at=` read back: x, y, width, height.
pub fn parse_at(arg: &str) -> Option<[i32; 4]> {
    let v: Vec<i32> = arg.strip_prefix(AT_ARG)?.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    <[i32; 4]>::try_from(v).ok()
}
