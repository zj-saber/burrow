//! Copying, moving, deleting, renaming and creating files, as the Python app does them.
//! Everything that touches a disk runs on a background thread; the window only gets told.

use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::CopyFileExW;

const PROGRESS_CONTINUE: u32 = 0;
const PROGRESS_CANCEL: u32 = 1;
use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW};

use crate::shell::{os_message, wide};
use burrow_core::walk::join;

const REPARSE_POINT: u32 = 0x400;
const READONLY: u32 = 0x1;

fn lower(p: &str) -> String {
    p.trim_end_matches('\\').to_lowercase()
}

/// A typed path as the disk spells it ("c:\users" -> "C:\Users"), so the title, crumbs and
/// saved tabs read as in Explorer. Parts that can't be looked up stay as typed. Touches the
/// disk: never on the window's thread.
pub fn true_case(path: &str) -> String {
    use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    let real_name = |p: &str| -> Option<String> {
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let h = unsafe { FindFirstFileW(wide(p).as_ptr(), &mut data) };
        if h as isize == -1 {
            return None;
        }
        unsafe { FindClose(h) };
        let n = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
        Some(String::from_utf16_lossy(&data.cFileName[..n]))
    };
    if path.starts_with("::") {
        return path.to_string(); // Home, a tag's list: places, not paths
    }
    let (mut cur, rest) = if let Some(r) = path.strip_prefix(r"\\") {
        let mut it = r.splitn(3, '\\');
        let (server, share) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        (format!(r"\\{server}\{share}"), it.next().unwrap_or(""))
    } else if path.len() >= 2 && path.as_bytes()[1] == b':' {
        (path[..2].to_ascii_uppercase(), &path[2..])
    } else {
        return path.to_string();
    };
    for part in rest.split('\\').filter(|p| !p.is_empty()) {
        let here = format!(r"{cur}\{part}");
        let real = if part.contains(['*', '?']) || part == "." || part == ".." { None } else { real_name(&here) };
        cur = format!(r"{cur}\{}", real.unwrap_or_else(|| part.to_string()));
    }
    if cur.len() == 2 {
        cur.push('\\'); // "C:" -> "C:\"
    }
    cur
}

pub fn same_path(a: &str, b: &str) -> bool {
    lower(a) == lower(b)
}

/// Whether `child` is `parent` or somewhere inside it.
pub fn is_inside(child: &str, parent: &str) -> bool {
    let (c, p) = (lower(child), lower(parent));
    c == p || c.starts_with(&format!("{p}\\"))
}

pub fn same_volume(a: &str, b: &str) -> bool {
    fn volume(p: &str) -> String {
        if let Some(rest) = p.strip_prefix("\\\\") {
            // \\pc\share
            let mut parts = rest.splitn(3, '\\');
            format!("{}\\{}", parts.next().unwrap_or(""), parts.next().unwrap_or("")).to_lowercase()
        } else {
            p.get(..2).unwrap_or(p).to_lowercase()
        }
    }
    volume(a) == volume(b)
}

pub fn file_name(path: &str) -> &str {
    let t = path.trim_end_matches('\\');
    t.rsplit('\\').next().unwrap_or(t)
}

pub fn parent_of(path: &str) -> &str {
    let t = path.trim_end_matches('\\');
    match t.rfind('\\') {
        Some(i) if i == 2 && t.as_bytes()[1] == b':' => &t[..3], // "C:\"
        Some(i) => &t[..i],
        None => t,
    }
}

fn stem_ext(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// A name in `folder` that isn't taken: the name itself, else "name (2)", "name (3)"…; or, for
/// a copy into the same folder, "name - Copy", "name - Copy (2)"…
pub fn free_name(folder: &str, name: &str, is_dir: bool, copy_style: bool, force_new: bool, exists: impl Fn(&str) -> bool) -> String {
    if !copy_style && !force_new {
        let p = join(folder, name);
        if !exists(&p) {
            return p;
        }
    }
    let (stem, ext) = stem_ext(name, is_dir);
    (1..)
        .map(|i| {
            let cand = match (copy_style, i) {
                (true, 1) => format!("{stem} - Copy{ext}"),
                (true, _) => format!("{stem} - Copy ({i}){ext}"),
                (false, _) => format!("{stem} ({}){ext}", i + 1),
            };
            join(folder, &cand)
        })
        .find(|p| !exists(p))
        .unwrap()
}

pub fn exists(p: &str) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

fn is_dir(p: &str) -> bool {
    std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn is_link(m: &std::fs::Metadata) -> bool {
    m.file_attributes() & REPARSE_POINT != 0
}

fn err_text(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(code) => os_message(code as u32),
        None => e.to_string(),
    }
}

// ----- planning a copy or move

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    New,
    Overwrite,
    /// a file or folder of that name is already there: Replace, Skip or Keep both?
    Conflict,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub src: String,
    pub dst: String,
    pub mode: Mode,
}

#[derive(Default)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub problems: Vec<String>,
}

impl Plan {
    pub fn conflicts(&self) -> Vec<&str> {
        self.steps.iter().filter(|s| s.mode == Mode::Conflict).map(|s| file_name(&s.src)).collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Choice {
    Replace,
    Skip,
    KeepBoth,
}

/// What copying (or moving) `sources` into `target` means, step by step. Touches the disk:
/// call it on a background thread.
pub fn plan(sources: &[String], target: &str, moving: bool) -> Plan {
    let mut plan = Plan::default();
    if !is_dir(target) {
        plan.problems.push(format!("The destination folder doesn't exist: {target}"));
        return plan;
    }
    for s in sources {
        let s = s.trim_end_matches('\\');
        let name = file_name(s);
        if !exists(s) {
            plan.problems.push(format!("Not found: {s}"));
        } else if s.len() <= 2 {
            plan.problems.push(format!("Can't copy a whole drive: {s}"));
        } else if is_dir(s) && is_inside(target, s) {
            plan.problems.push(format!("Can't put a folder inside itself: {s}"));
        } else if moving && same_path(parent_of(s), target) {
            // already there
        } else {
            let dst = join(target, name);
            if same_path(&dst, s) {
                // a copy into its own folder: "name - Copy"
                let d = free_name(target, name, is_dir(s), true, false, exists);
                plan.steps.push(Step { src: s.into(), dst: d, mode: Mode::New });
            } else if exists(&dst) {
                if is_inside(s, &dst) {
                    plan.problems.push(format!("Can't replace “{name}” with an item that is inside it."));
                } else {
                    plan.steps.push(Step { src: s.into(), dst, mode: Mode::Conflict });
                }
            } else {
                plan.steps.push(Step { src: s.into(), dst, mode: Mode::New });
            }
        }
    }
    plan
}

/// The steps once you've said what to do with the names already taken. (Keep both looks for
/// free names: background thread.)
pub fn resolve(steps: Vec<Step>, choice: Choice, target: &str) -> Vec<Step> {
    steps
        .into_iter()
        .filter_map(|mut s| {
            if s.mode == Mode::Conflict {
                match choice {
                    Choice::Replace => s.mode = Mode::Overwrite,
                    Choice::Skip => return None,
                    Choice::KeepBoth => {
                        s.dst = free_name(target, file_name(&s.src), is_dir(&s.src), false, true, exists);
                        s.mode = Mode::New;
                    }
                }
            }
            Some(s)
        })
        .collect()
}

// ----- the copier

static JOB_IDS: AtomicU64 = AtomicU64::new(1);

/// One copy or move, as the window sees it while it runs.
pub struct Job {
    id: u64,
    pub moving: bool,
    pub label: String,
    pub cancel: AtomicBool,
    /// held (the pill's pause button): the copy stops where it is, files stay open
    pub paused: AtomicBool,
    /// waiting for the copy before it to finish (setting copy_queue)
    pub waiting: AtomicBool,
    /// takes its turn in the queue instead of running beside other copies
    pub queued: AtomicBool,
    /// reads every copied file back and compares it with the original (a move deletes the
    /// original only when they match)
    pub verify: AtomicBool,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub finished: AtomicBool,
    pub errors: Mutex<Vec<String>>,
    /// the steps done, for Undo; and whether it's undoable (an undo itself isn't)
    pub done_steps: Mutex<Vec<Step>>,
    pub record: AtomicBool,
}

impl Job {
    pub fn new(moving: bool, label: String) -> Job {
        Job {
            id: JOB_IDS.fetch_add(1, Ordering::Relaxed),
            moving,
            label,
            cancel: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            queued: AtomicBool::new(false),
            verify: AtomicBool::new(false),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            errors: Mutex::new(vec![]),
            done_steps: Mutex::new(vec![]),
            record: AtomicBool::new(true),
        }
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    /// Waits here while the job is paused (not after a cancel).
    fn hold(&self) {
        while self.paused.load(Ordering::Relaxed) && !self.cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fn error(&self, path: &str, e: &std::io::Error) {
        self.errors.lock().unwrap().push(format!("{path}: {}", err_text(e)));
    }
}

/// Bytes to copy for one source (a whole folder tree), for the progress pill.
fn size(path: &str) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(path) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    if is_link(&m) {
        return 0;
    }
    std::fs::read_dir(path)
        .map(|rd| rd.flatten().map(|e| size(&e.path().to_string_lossy())).sum())
        .unwrap_or(0)
}

fn clear_readonly(p: &str) {
    if let Ok(m) = std::fs::symlink_metadata(p) {
        if m.file_attributes() & READONLY != 0 {
            let mut perms = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(p, perms);
        }
    }
}

/// Removes a file, a link, or a whole folder (read-only files included).
pub fn remove(p: &str) -> std::io::Result<()> {
    let m = std::fs::symlink_metadata(p)?;
    if m.is_dir() && !is_link(&m) {
        for e in std::fs::read_dir(p)?.flatten() {
            remove(&e.path().to_string_lossy())?;
        }
        clear_readonly(p);
        std::fs::remove_dir(p)
    } else if m.is_dir() {
        std::fs::remove_dir(p) // a link to a folder: the link only
    } else {
        clear_readonly(p);
        std::fs::remove_file(p)
    }
}

struct Progress<'a> {
    job: &'a Job,
    base: u64,
}

unsafe extern "system" fn on_progress(_total: i64, moved: i64, _: i64, _: i64, _: u32, _: u32, _: HANDLE, _: HANDLE, data: *const core::ffi::c_void) -> u32 {
    let p = unsafe { &*(data as *const Progress) };
    p.job.done.store(p.base + moved as u64, Ordering::Relaxed);
    p.job.hold(); // paused: Windows' copy waits in here, mid-file
    if p.job.cancelled() { PROGRESS_CANCEL } else { PROGRESS_CONTINUE }
}

/// One file, by Windows (attributes and dates kept); a cancelled copy leaves no half file.
fn copy_file(job: &Job, src: &str, dst: &str) -> std::io::Result<()> {
    if exists(dst) {
        if is_dir(dst) {
            remove(dst)?;
        } else {
            clear_readonly(dst);
        }
    }
    let progress = Progress { job, base: job.done.load(Ordering::Relaxed) };
    let (s, d) = (wide(src), wide(dst));
    let ok = unsafe { CopyFileExW(s.as_ptr(), d.as_ptr(), Some(on_progress), &progress as *const Progress as *const _, null_mut(), 0) };
    if ok == 0 {
        let e = std::io::Error::last_os_error();
        return if job.cancelled() { Ok(()) } else { Err(e) };
    }
    if job.verify.load(Ordering::Relaxed) && !job.cancelled() {
        match same_content(job, src, dst) {
            Ok(true) => {}
            Ok(false) if job.cancelled() => {}
            Ok(false) => {
                let _ = remove(dst); // never leave a copy that looks right but isn't
                return Err(std::io::Error::other("the copy didn't match the original, so it was removed"));
            }
            Err(e) => return Err(std::io::Error::other(format!("the copy couldn't be checked ({})", err_text(&e)))),
        }
    }
    Ok(())
}

const VERIFY_CHUNK: usize = 1 << 20;
const SECTOR: usize = 4096;
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;

/// Reads `buf.len()` bytes or up to the end of the file.
fn fill(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use std::io::Read;
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Whether the copy holds the same bytes as the original. The copy is read past Windows'
/// cache where the disk allows it (so it's what was written, not what's still in memory).
/// Counts the bytes read on the pill; pausing and cancelling work as during the copy.
fn same_content(job: &Job, src: &str, dst: &str) -> std::io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut a = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN).open(src)?;
    let open_copy = |flags: u32| std::fs::OpenOptions::new().read(true).custom_flags(flags).open(dst);
    let (mut b, uncached) = match open_copy(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN) {
        Ok(f) => (f, true),
        Err(_) => (open_copy(FILE_FLAG_SEQUENTIAL_SCAN)?, false),
    };
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    // reads past the cache need a buffer that starts on a sector boundary
    let mut raw = vec![0u8; VERIFY_CHUNK + SECTOR];
    let skip = raw.as_ptr().align_offset(SECTOR);
    let theirs = &mut raw[skip..skip + VERIFY_CHUNK];
    let mut ours = vec![0u8; VERIFY_CHUNK];
    loop {
        job.hold();
        if job.cancelled() {
            return Ok(false);
        }
        let n = if uncached {
            // the last read past the cache comes back short; every other one is whole
            use std::io::Read;
            let mut n = 0;
            while n < VERIFY_CHUNK {
                match b.read(&mut theirs[n..])? {
                    0 => break,
                    k => n += k,
                }
                if n % SECTOR != 0 {
                    break;
                }
            }
            n
        } else {
            fill(&mut b, theirs)?
        };
        if n == 0 {
            let mut one = [0u8; 1];
            return Ok(fill(&mut a, &mut one)? == 0); // both ended together
        }
        let m = fill(&mut a, &mut ours[..n])?;
        if m != n || ours[..n] != theirs[..n] {
            return Ok(false);
        }
        job.done.fetch_add(n as u64, Ordering::Relaxed);
    }
}

/// A folder and everything in it; links and junctions are skipped, not followed.
fn copy_tree(job: &Job, src: &str, dst: &str) {
    if exists(dst) && !is_dir(dst) {
        if let Err(e) = remove(dst) {
            return job.error(dst, &e);
        }
    }
    if let Err(e) = std::fs::create_dir_all(dst) {
        return job.error(dst, &e);
    }
    let items = match std::fs::read_dir(src) {
        Ok(rd) => rd.flatten().collect::<Vec<_>>(),
        Err(e) => return job.error(src, &e),
    };
    for e in items {
        job.hold();
        if job.cancelled() {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        let (s, d) = (join(src, &name), join(dst, &name));
        match e.metadata() {
            Ok(m) if is_link(&m) => job.errors.lock().unwrap().push(format!("{s}: skipped (link or junction)")),
            Ok(m) if m.is_dir() => copy_tree(job, &s, &d),
            Ok(_) => {
                if let Err(err) = copy_file(job, &s, &d) {
                    job.error(&s, &err);
                }
            }
            Err(err) => job.error(&s, &err),
        }
    }
}

/// A folder moved onto one of the same name on the same drive: their contents merge.
fn merge_rename(job: &Job, src: &str, dst: &str) {
    let items = match std::fs::read_dir(src) {
        Ok(rd) => rd.flatten().collect::<Vec<_>>(),
        Err(e) => return job.error(src, &e),
    };
    for e in items {
        let name = e.file_name().to_string_lossy().to_string();
        let (s, d) = (join(src, &name), join(dst, &name));
        let r = (|| {
            if exists(&d) {
                if is_dir(&s) && is_dir(&d) {
                    merge_rename(job, &s, &d);
                    return Ok(());
                }
                remove(&d)?;
            }
            std::fs::rename(&s, &d)
        })();
        if let Err(err) = r {
            job.error(&s, &err);
        }
    }
    let _ = std::fs::remove_dir(src);
}

fn step(job: &Job, s: &Step) -> std::io::Result<()> {
    let src_dir = std::fs::symlink_metadata(&s.src).map(|m| m.is_dir() && !is_link(&m)).unwrap_or(false);
    if job.moving && same_volume(&s.src, &s.dst) {
        if s.mode == Mode::Overwrite && exists(&s.dst) {
            if src_dir && is_dir(&s.dst) {
                merge_rename(job, &s.src, &s.dst);
                return Ok(());
            }
            remove(&s.dst)?;
        }
        return std::fs::rename(&s.src, &s.dst);
    }
    let errors_before = job.errors.lock().unwrap().len();
    if src_dir {
        copy_tree(job, &s.src, &s.dst);
        if job.moving && !job.cancelled() && job.errors.lock().unwrap().len() == errors_before {
            remove(&s.src)?;
        }
    } else {
        copy_file(job, &s.src, &s.dst)?;
        if job.moving && !job.cancelled() {
            remove(&s.src)?;
        }
    }
    Ok(())
}

// The queue: with setting copy_queue, copies and moves run one after the other (on one disk,
// two at once are both slower, and a NAS is no different), in the order they were started.
// A move within one drive is only a rename, so it never waits.
static QUEUE: Mutex<Vec<u64>> = Mutex::new(vec![]);
static TURN: Condvar = Condvar::new();

/// Leaves the queue when the job ends, however it ends.
struct InQueue(u64);

impl Drop for InQueue {
    fn drop(&mut self) {
        QUEUE.lock().unwrap().retain(|&id| id != self.0);
        TURN.notify_all();
    }
}

/// Waits for the jobs started before this one. Returns its place, given back when it's dropped.
fn take_turn(job: &Job) -> InQueue {
    let mut q = QUEUE.lock().unwrap();
    q.push(job.id);
    let place = InQueue(job.id);
    job.waiting.store(q.first() != Some(&job.id), Ordering::Relaxed);
    while q.first() != Some(&job.id) && !job.cancelled() {
        q = TURN.wait_timeout(q, Duration::from_millis(200)).unwrap().0;
    }
    job.waiting.store(false, Ordering::Relaxed);
    place
}

/// Runs a copy or move (on a background thread), collecting errors instead of stopping.
pub fn run(job: &Job, steps: &[Step]) {
    let renames = |s: &Step| job.moving && same_volume(&s.src, &s.dst);
    let _turn = (job.queued.load(Ordering::Relaxed) && !steps.iter().all(renames)).then(|| take_turn(job));
    let mut total: u64 = steps.iter().filter(|s| !renames(s)).map(|s| size(&s.src)).sum();
    if job.verify.load(Ordering::Relaxed) {
        total *= 2; // each byte written is read back once
    }
    job.total.store(total, Ordering::Relaxed);
    for s in steps {
        job.hold();
        if job.cancelled() {
            break;
        }
        match step(job, s) {
            Err(e) => job.error(&s.src, &e),
            Ok(()) if !job.cancelled() => job.done_steps.lock().unwrap().push(s.clone()),
            Ok(()) => {}
        }
    }
    job.finished.store(true, Ordering::Release);
}

// ----- delete, rename, create

/// Windows' own delete: to the Recycle Bin, or for good. Windows shows its own progress for
/// a big one. Returns Windows' code (0 = done) and whether it was cancelled.
pub fn delete(paths: &[String], permanent: bool) -> (i32, bool) {
    if let (false, Ok(bin)) = (permanent, std::env::var(crate::undo::TEST_BIN)) {
        crate::undo::test_recycle(&bin, paths);
        return (0, false);
    }
    let mut from: Vec<u16> = vec![];
    for p in paths {
        from.extend(p.encode_utf16());
        from.push(0);
    }
    from.push(0);
    let mut flags = FOF_NOCONFIRMATION | FOF_NOERRORUI;
    if !permanent {
        flags |= FOF_ALLOWUNDO | FOF_WANTNUKEWARNING;
    }
    let mut op = SHFILEOPSTRUCTW {
        hwnd: null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: null(),
        fFlags: flags as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: null_mut(),
        lpszProgressTitle: null(),
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    (code, op.fAnyOperationsAborted != 0)
}

/// The programs that have these files open (in a folder: the files in it, up to 500), by
/// their names, as Windows' Restart Manager tells installers. Empty if none or unknown.
/// Touches the disk: call it on a thread.
pub fn holders(paths: &[String]) -> Vec<String> {
    use windows_sys::Win32::System::RestartManager::*;
    let mut files: Vec<String> = vec![];
    for p in paths {
        if Path::new(p).is_dir() {
            files_under(Path::new(p), &mut files);
        } else {
            files.push(p.clone());
        }
        if files.len() >= 500 {
            break;
        }
    }
    if files.is_empty() {
        return vec![];
    }
    let wides: Vec<Vec<u16>> = files.iter().map(|f| f.encode_utf16().chain(Some(0)).collect()).collect();
    let ptrs: Vec<*const u16> = wides.iter().map(|w| w.as_ptr()).collect();
    let mut names = vec![];
    unsafe {
        let mut session = 0u32;
        let mut key = [0u16; 64];
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != 0 {
            return vec![];
        }
        if RmRegisterResources(session, ptrs.len() as u32, ptrs.as_ptr(), 0, null(), 0, null()) == 0 {
            let (mut need, mut have, mut reasons) = (0u32, 0u32, 0u32);
            let _ = RmGetList(session, &mut need, &mut have, null_mut(), &mut reasons);
            if need > 0 {
                let mut infos: Vec<RM_PROCESS_INFO> = vec![std::mem::zeroed(); need as usize];
                have = need;
                if RmGetList(session, &mut need, &mut have, infos.as_mut_ptr(), &mut reasons) == 0 {
                    for i in &infos[..have as usize] {
                        let n = i.strAppName.iter().position(|&c| c == 0).unwrap_or(i.strAppName.len());
                        let name = String::from_utf16_lossy(&i.strAppName[..n]);
                        if !name.is_empty() && !names.contains(&name) {
                            names.push(name);
                        }
                    }
                }
            }
        }
        RmEndSession(session);
    }
    names
}

/// The files in a folder and its subfolders, up to 500 in all.
fn files_under(dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if out.len() >= 500 {
            return;
        }
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            files_under(&p, out);
        } else {
            out.push(p.to_string_lossy().to_string());
        }
    }
}

/// Why a name can't be used, if it can't.
pub fn bad_name(name: &str) -> Option<String> {
    let t = name.trim();
    if t.is_empty() {
        return Some("A name can't be empty".into());
    }
    if let Some(c) = name.chars().find(|c| "\\/:*?\"<>|".contains(*c) || c.is_control()) {
        return Some(format!("A name can't contain {c}"));
    }
    if t == "." || t == ".." || name.ends_with('.') || name.ends_with(' ') {
        return Some("A name can't end with a dot or a space".into());
    }
    None
}

pub fn rename(folder: &str, old: &str, new: &str) -> Result<(), String> {
    if let Some(why) = bad_name(new) {
        return Err(why);
    }
    let (from, to) = (join(folder, old), join(folder, new));
    // only the case changing is fine; anything else must not replace what's there
    if !old.eq_ignore_ascii_case(new) && exists(&to) {
        return Err(format!("“{new}” already exists here"));
    }
    std::fs::rename(&from, &to).map_err(|e| err_text(&e))
}

/// Renames (old path, new path) pairs in two steps, so names can swap. Returns what went
/// wrong; one whose second step fails gets its old name back.
pub fn rename_all(pairs: &[(String, String)]) -> Vec<String> {
    let (mut errors, mut staged) = (vec![], vec![]);
    for (i, (old, new)) in pairs.iter().enumerate() {
        let tmp = format!("{}\\.burrow-rename-{}-{i}", parent_of(old).trim_end_matches('\\'), std::process::id());
        match std::fs::rename(old, &tmp) {
            Ok(()) => staged.push((old, tmp, new)),
            Err(e) => errors.push(format!("{}: {}", file_name(old), err_text(&e))),
        }
    }
    for (old, tmp, new) in staged {
        if let Err(e) = std::fs::rename(&tmp, new) {
            errors.push(format!("{} → {}: {}", file_name(old), file_name(new), err_text(&e)));
            let _ = std::fs::rename(&tmp, old);
        }
    }
    errors
}

/// A new folder or empty file with a free name; its name.
pub fn create(folder: &str, name: &str, dir: bool) -> Result<String, String> {
    let p = free_name(folder, name, dir, false, false, exists);
    let r = if dir { std::fs::create_dir(&p) } else { std::fs::OpenOptions::new().write(true).create_new(true).open(&p).map(|_| ()) };
    r.map(|_| file_name(&p).to_string()).map_err(|e| format!("Couldn't create “{}”: {}", file_name(&p), err_text(&e)))
}

// ----- TeraCopy

/// TeraCopy.exe: the one set in Settings, else where it's usually installed.
pub fn find_teracopy(configured: &str) -> Option<String> {
    if !configured.is_empty() && Path::new(configured).is_file() {
        return Some(configured.to_string());
    }
    if let Some(p) = crate::shell::app_path("TeraCopy.exe") {
        if Path::new(&p).is_file() {
            return Some(p);
        }
    }
    let local = std::env::var("LOCALAPPDATA").map(|l| format!("{l}\\Programs")).unwrap_or_default();
    ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .chain([local])
        .filter(|b| !b.is_empty())
        .map(|b| format!("{b}\\TeraCopy\\TeraCopy.exe"))
        .find(|p| Path::new(p).is_file())
}

/// TeraCopy's command line: `TeraCopy.exe Copy|Move <source> <target>\`, the source being
/// `*"listfile"` for several items. (It reads its command line without backslash escapes.)
pub fn teracopy_command(exe: &str, sources: &[String], list_file: Option<&str>, target: &str, moving: bool, close: bool) -> String {
    let op = if moving { "Move" } else { "Copy" };
    let tgt = if target.ends_with('\\') { target.to_string() } else { format!("{target}\\") };
    let src = match list_file {
        Some(l) => format!("*\"{l}\""),
        None => format!("\"{}\"", sources[0]),
    };
    let mut cmd = format!("\"{exe}\" {op} {src} \"{tgt}\"");
    if close {
        cmd.push_str(" /Close");
    }
    cmd
}

/// Hands a copy or move to TeraCopy.
pub fn teracopy(exe: &str, sources: &[String], target: &str, moving: bool, close: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let list = if sources.len() > 1 {
        let dir = std::env::temp_dir().join("Burrow");
        let _ = std::fs::create_dir_all(&dir);
        cleanup_teracopy_lists(&dir);
        let f = dir.join(format!("teracopy-{}-{}.txt", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
        // UTF-16 with a BOM, one path per line
        let mut bytes = vec![0xFF, 0xFE];
        for u in sources.join("\r\n").encode_utf16().chain("\r\n".encode_utf16()) {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        std::fs::write(&f, bytes).map_err(|e| err_text(&e))?;
        Some(f.to_string_lossy().to_string())
    } else {
        None
    };
    let cmd = teracopy_command(exe, sources, list.as_deref(), target, moving, close);
    let args = cmd[exe.len() + 2..].trim_start();
    std::process::Command::new(exe).raw_arg(args).spawn().map(|_| ()).map_err(|e| format!("Couldn't start TeraCopy: {}", err_text(&e)))
}

/// TeraCopy file lists older than a day.
fn cleanup_teracopy_lists(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 86400);
        if old && e.file_name().to_string_lossy().starts_with("teracopy-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn typed_paths_get_the_disks_spelling() {
        let tmp = std::env::temp_dir().to_string_lossy().trim_end_matches('\\').to_string();
        assert_eq!(true_case(&tmp.to_lowercase()), tmp);
        assert_eq!(true_case("c:"), r"C:\");
        let missing = format!(r"{tmp}\No Such Folder 123");
        assert_eq!(true_case(&missing.to_lowercase()), format!(r"{tmp}\no such folder 123"));
    }

    #[test]
    fn names_and_paths() {
        let taken: HashSet<&str> = ["C:\\d\\a.txt", "C:\\d\\a (2).txt", "C:\\d\\a - Copy.txt", "C:\\d\\New folder"].into();
        let ex = |p: &str| taken.contains(p);
        assert_eq!(free_name("C:\\d", "b.txt", false, false, false, ex), "C:\\d\\b.txt");
        assert_eq!(free_name("C:\\d", "a.txt", false, false, false, ex), "C:\\d\\a (3).txt");
        assert_eq!(free_name("C:\\d", "a.txt", false, true, false, ex), "C:\\d\\a - Copy (2).txt");
        assert_eq!(free_name("C:\\d", "New folder", true, false, false, ex), "C:\\d\\New folder (2)");
        assert_eq!(free_name("C:\\d", "b.txt", false, false, true, ex), "C:\\d\\b (2).txt"); // keep both
        assert_eq!(free_name("C:\\", ".gitignore", false, true, false, ex), "C:\\.gitignore - Copy");
        assert!(is_inside("C:\\a\\b", "c:\\A"));
        assert!(is_inside("C:\\a", "C:\\a\\"));
        assert!(!is_inside("C:\\ab", "C:\\a"));
        assert!(same_volume("c:\\x", "C:\\y"));
        assert!(!same_volume("C:\\x", "D:\\x"));
        assert!(same_volume("\\\\pc\\share\\a", "\\\\PC\\Share\\b"));
        assert!(!same_volume("\\\\pc\\one\\a", "\\\\pc\\two\\a"));
        assert_eq!(parent_of("C:\\a\\b.txt"), "C:\\a");
        assert_eq!(parent_of("C:\\a"), "C:\\");
        assert_eq!(file_name("C:\\a\\b\\"), "b");
        assert!(bad_name("a:b").is_some() && bad_name("  ").is_some() && bad_name("x.").is_some());
        assert!(bad_name("Report (final).txt").is_none());
    }

    #[test]
    fn teracopy_command_line() {
        let one = teracopy_command("C:\\TC\\TeraCopy.exe", &["C:\\a b\\x.txt".into()], None, "D:\\to", false, false);
        assert_eq!(one, "\"C:\\TC\\TeraCopy.exe\" Copy \"C:\\a b\\x.txt\" \"D:\\to\\\"");
        let many = teracopy_command("T.exe", &["a".into(), "b".into()], Some("C:\\t\\list.txt"), "D:\\", true, true);
        assert_eq!(many, "\"T.exe\" Move *\"C:\\t\\list.txt\" \"D:\\\" /Close");
    }

    fn sandbox(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("burrow-fileops-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().to_string()
    }

    #[test]
    fn copy_move_and_conflicts() {
        let d = sandbox("copy");
        let (src, dst) = (join(&d, "src"), join(&d, "dst"));
        std::fs::create_dir_all(join(&src, "folder\\deep")).unwrap();
        std::fs::write(join(&src, "folder\\deep\\f.txt"), "deep").unwrap();
        std::fs::write(join(&src, "a.txt"), "new a").unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(join(&dst, "a.txt"), "old a").unwrap();

        let sources = vec![join(&src, "a.txt"), join(&src, "folder")];
        let p = plan(&sources, &dst, false);
        assert!(p.problems.is_empty());
        assert_eq!(p.conflicts(), ["a.txt"]);
        // Keep both: a (2).txt next to the old one
        let steps = resolve(p.steps.clone(), Choice::KeepBoth, &dst);
        let job = Job::new(false, String::new());
        run(&job, &steps);
        assert!(job.errors.lock().unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(join(&dst, "a.txt")).unwrap(), "old a");
        assert_eq!(std::fs::read_to_string(join(&dst, "a (2).txt")).unwrap(), "new a");
        assert_eq!(std::fs::read_to_string(join(&dst, "folder\\deep\\f.txt")).unwrap(), "deep");
        assert_eq!(job.done.load(Ordering::Relaxed), job.total.load(Ordering::Relaxed));
        // Replace
        let steps = resolve(plan(&sources[..1], &dst, false).steps, Choice::Replace, &dst);
        run(&Job::new(false, String::new()), &steps);
        assert_eq!(std::fs::read_to_string(join(&dst, "a.txt")).unwrap(), "new a");
        // Skip
        std::fs::write(join(&src, "a.txt"), "newer").unwrap();
        let steps = resolve(plan(&sources[..1], &dst, false).steps, Choice::Skip, &dst);
        assert!(steps.is_empty());
        // a copy into its own folder
        let steps = plan(&[join(&dst, "a.txt")], &dst, false).steps;
        assert_eq!(file_name(&steps[0].dst), "a - Copy.txt");
        // problems
        let p = plan(&[join(&src, "folder"), join(&src, "nope")], &join(&src, "folder\\deep"), false);
        assert_eq!(p.problems.len(), 2);
        assert!(plan(&[join(&src, "a.txt")], &src, true).steps.is_empty()); // moving where it is

        // move (same drive): merging a folder onto one of the same name
        let steps = resolve(plan(&[join(&src, "folder")], &dst, true).steps, Choice::Replace, &dst);
        std::fs::write(join(&src, "folder\\deep\\g.txt"), "g").unwrap();
        let job = Job::new(true, String::new());
        run(&job, &steps);
        assert!(job.errors.lock().unwrap().is_empty(), "{:?}", job.errors.lock().unwrap());
        assert!(!exists(&join(&src, "folder")));
        assert!(exists(&join(&dst, "folder\\deep\\g.txt")) && exists(&join(&dst, "folder\\deep\\f.txt")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn verified_copies_and_moves() {
        let d = sandbox("verify");
        // past several read chunks and not a whole number of sectors: the last read is short
        let big: Vec<u8> = (0..(3 * VERIFY_CHUNK + 1234)).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(join(&d, "big.bin"), &big).unwrap();
        std::fs::write(join(&d, "empty.bin"), b"").unwrap();
        std::fs::create_dir_all(join(&d, "to")).unwrap();
        let job = Job::new(false, String::new());
        job.verify.store(true, Ordering::Relaxed);
        run(&job, &plan(&[join(&d, "big.bin"), join(&d, "empty.bin")], &join(&d, "to"), false).steps);
        assert!(job.errors.lock().unwrap().is_empty(), "{:?}", job.errors.lock().unwrap());
        assert_eq!(std::fs::read(join(&d, "to\\big.bin")).unwrap(), big);
        assert_eq!(job.done.load(Ordering::Relaxed), job.total.load(Ordering::Relaxed)); // read back counted
        assert_eq!(job.total.load(Ordering::Relaxed), 2 * big.len() as u64);
        // a copy that differs, by one byte or by its length
        let check = Job::new(false, String::new());
        assert!(same_content(&check, &join(&d, "big.bin"), &join(&d, "to\\big.bin")).unwrap());
        let mut bad = big.clone();
        bad[2 * VERIFY_CHUNK + 5] ^= 1;
        std::fs::write(join(&d, "bad.bin"), &bad).unwrap();
        assert!(!same_content(&check, &join(&d, "big.bin"), &join(&d, "bad.bin")).unwrap());
        std::fs::write(join(&d, "bad.bin"), &big[..big.len() - 1]).unwrap();
        assert!(!same_content(&check, &join(&d, "big.bin"), &join(&d, "bad.bin")).unwrap());
        assert!(same_content(&check, &join(&d, "empty.bin"), &join(&d, "to\\empty.bin")).unwrap());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn queued_jobs_wait_their_turn_and_pause_holds() {
        let d = sandbox("queue");
        std::fs::write(join(&d, "a.txt"), "a").unwrap();
        std::fs::write(join(&d, "b.txt"), "b").unwrap();
        for f in ["one", "two"] {
            std::fs::create_dir_all(join(&d, f)).unwrap();
        }
        let first = std::sync::Arc::new(Job::new(false, String::new()));
        first.queued.store(true, Ordering::Relaxed);
        first.paused.store(true, Ordering::Relaxed);
        let second = std::sync::Arc::new(Job::new(false, String::new()));
        second.queued.store(true, Ordering::Relaxed);
        let steps1 = plan(&[join(&d, "a.txt")], &join(&d, "one"), false).steps;
        let steps2 = plan(&[join(&d, "b.txt")], &join(&d, "two"), false).steps;
        let j1 = first.clone();
        let t1 = std::thread::spawn(move || run(&j1, &steps1));
        while !QUEUE.lock().unwrap().contains(&first.id) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let j2 = second.clone();
        let t2 = std::thread::spawn(move || run(&j2, &steps2));
        std::thread::sleep(Duration::from_millis(400));
        // the first is paused before its first file; the second waits behind it
        assert!(!exists(&join(&d, "one\\a.txt")) && !exists(&join(&d, "two\\b.txt")));
        assert!(second.waiting.load(Ordering::Relaxed));
        first.paused.store(false, Ordering::Relaxed);
        t1.join().unwrap();
        t2.join().unwrap();
        assert!(exists(&join(&d, "one\\a.txt")) && exists(&join(&d, "two\\b.txt")));
        assert!(!second.waiting.load(Ordering::Relaxed));
        assert!(!QUEUE.lock().unwrap().iter().any(|&id| id == first.id || id == second.id));
        // cancelling a waiting job lets it go without running
        let a = std::sync::Arc::new(Job::new(false, String::new()));
        a.queued.store(true, Ordering::Relaxed);
        a.paused.store(true, Ordering::Relaxed);
        let b = std::sync::Arc::new(Job::new(false, String::new()));
        b.queued.store(true, Ordering::Relaxed);
        let (ja, jb) = (a.clone(), b.clone());
        let sa = plan(&[join(&d, "a.txt")], &join(&d, "two"), false).steps;
        let sb = plan(&[join(&d, "b.txt")], &join(&d, "one"), false).steps;
        let ta = std::thread::spawn(move || run(&ja, &sa));
        while !QUEUE.lock().unwrap().contains(&a.id) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let tb = std::thread::spawn(move || run(&jb, &sb));
        std::thread::sleep(Duration::from_millis(200));
        b.cancel.store(true, Ordering::Relaxed);
        tb.join().unwrap();
        assert!(!exists(&join(&d, "one\\b.txt")));
        a.paused.store(false, Ordering::Relaxed);
        ta.join().unwrap();
        assert!(exists(&join(&d, "two\\a.txt")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn create_rename_remove() {
        let d = sandbox("create");
        assert_eq!(create(&d, "New folder", true).unwrap(), "New folder");
        assert_eq!(create(&d, "New folder", true).unwrap(), "New folder (2)");
        assert_eq!(create(&d, "New Text Document.txt", false).unwrap(), "New Text Document.txt");
        assert!(rename(&d, "New folder (2)", "New folder").is_err()); // taken
        assert!(rename(&d, "New folder (2)", "bad|name").is_err());
        rename(&d, "New folder (2)", "Second").unwrap();
        rename(&d, "Second", "SECOND").unwrap(); // only the case
        assert!(exists(&join(&d, "SECOND")));
        std::fs::write(join(&d, "SECOND\\ro.txt"), "x").unwrap();
        let mut perms = std::fs::metadata(join(&d, "SECOND\\ro.txt")).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(join(&d, "SECOND\\ro.txt"), perms).unwrap();
        remove(&join(&d, "SECOND")).unwrap(); // read-only files too
        assert!(!exists(&join(&d, "SECOND")));
        let (code, aborted) = delete(&[join(&d, "New folder")], true);
        assert_eq!((code, aborted), (0, false));
        assert!(!exists(&join(&d, "New folder")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
