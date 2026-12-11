//! Watches one folder (not its subfolders) for changes: files added, removed, renamed,
//! resized, rewritten or with new attributes. The details don't matter: any change means
//! "read the folder again", and the caller batches those.

use std::ptr::{null, null_mut};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Threading::*;

use crate::shell::wide;

pub struct Watcher {
    stop: isize,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// Starts watching `path`; `changed` runs on the watcher's thread after each change. A
    /// folder that can't be watched (some network shares) just never reports.
    pub fn new(path: &str, changed: impl Fn() + Send + 'static) -> Watcher {
        let stop = unsafe { CreateEventW(null(), 1, 0, null()) } as isize;
        let path = path.to_string();
        let thread = std::thread::Builder::new()
            .name("watch".into())
            .spawn(move || unsafe { watch(&path, stop as HANDLE, changed) })
            .ok();
        Watcher { stop, thread }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe { SetEvent(self.stop as HANDLE) };
        let stop = self.stop;
        let Some(t) = self.thread.take() else {
            unsafe { CloseHandle(stop as HANDLE) };
            return;
        };
        // a moment for it to let go of the folder (so it can be renamed or ejected right away);
        // a share that stopped answering can keep it for half a minute: then it's left to end
        // on a thread of its own, never holding up the window
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while !t.is_finished() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let finished = t.is_finished();
        let done = move || {
            let _ = t.join();
            unsafe { CloseHandle(stop as HANDLE) };
        };
        if finished {
            done();
        } else {
            std::thread::spawn(done);
        }
    }
}

unsafe fn watch(path: &str, stop: HANDLE, changed: impl Fn()) {
    unsafe {
        let dir = CreateFileW(
            wide(path).as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            null_mut(),
        );
        if dir == INVALID_HANDLE_VALUE {
            return;
        }
        if WaitForSingleObject(stop, 0) == WAIT_OBJECT_0 {
            CloseHandle(dir); // left while the share was slow to answer
            return;
        }
        let done = CreateEventW(null(), 1, 0, null());
        let mut buf = vec![0u64; 8192]; // 64 KB, 8-byte aligned as Windows requires
        loop {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = done;
            ResetEvent(done);
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_ATTRIBUTES;
            if ReadDirectoryChangesW(dir, buf.as_mut_ptr() as *mut _, (buf.len() * 8) as u32, 0, filter, null_mut(), &mut ov, None) == 0 {
                break;
            }
            let handles = [done, stop];
            let which = WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE);
            if which != WAIT_OBJECT_0 {
                CancelIoEx(dir, &ov);
                let mut n = 0;
                GetOverlappedResult(dir, &ov, &mut n, 1); // wait for the cancel to finish with buf
                break;
            }
            let mut n = 0;
            if GetOverlappedResult(dir, &ov, &mut n, 0) == 0 {
                changed(); // the folder went away, or the share dropped: the caller finds out
                break;
            }
            changed(); // n == 0 means too many changes to list: still just "changed"
        }
        CloseHandle(done);
        CloseHandle(dir);
    }
}
