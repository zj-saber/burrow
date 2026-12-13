//! Checksums (right-click ▸ Checksums, ☰ ▸ Tools, the palette): the MD5, SHA-1, SHA-256 or
//! SHA-512 of the selected files (folders: every file under them), read on a thread, one
//! algorithm at a time so it goes as fast as the disk. Paste a checksum to check it: the
//! algorithm follows its length and the file it matches turns green. Opened on a checksum list
//! (SHA256SUMS, file.iso.sha256, *.md5…), it checks every file the list names. Copy all and
//! Save list write the usual "hash *name" lines, which other tools read back.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{with, ChecksumWindow, SumRow};

pub const ALGOS: [&str; 4] = ["MD5", "SHA-1", "SHA-256", "SHA-512"];
const SHA256: usize = 2;

struct Row {
    path: String,
    /// as shown: the name, or the path under the folder that's open
    name: String,
    size: u64,
    /// what a checksum list says it should be (algorithm, lower-case hex)
    expected: Option<(usize, String)>,
    /// couldn't be read (or the list names a file that isn't there)
    error: Option<String>,
}

struct Sums {
    win: ChecksumWindow,
    rows: Vec<Row>,
    /// (row, algorithm) → hex
    done: HashMap<(usize, usize), String>,
    /// the folder lists are saved in
    folder: String,
    stop: Arc<AtomicBool>,
    /// bytes read of the run under way, and of all it reads
    read: Arc<AtomicU64>,
    total: u64,
    timer: slint::Timer,
    token: u64,
}

thread_local! {
    static TOOL: RefCell<Option<Sums>> = const { RefCell::new(None) };
}

/// From the menu: the selected items (with none selected, the files shown).
pub fn open() {
    let Some((picked, folder, theme)) = with(|s, ui| {
        if s.folder.starts_with("::") {
            return None;
        }
        let sel = crate::menu::selected(s);
        let picked: Vec<(String, bool)> = if sel.is_empty() {
            super::picked(s).into_iter().filter(|(_, d, _)| !d).map(|(p, d, _)| (p, d)).collect()
        } else {
            sel
        };
        Some((picked, s.folder.clone(), super::theme(ui)))
    }) else {
        return;
    };
    open_on(picked, folder, theme);
}

fn open_on(picked: Vec<(String, bool)>, folder: String, theme: i32) {
    close();
    let Ok(win) = ChecksumWindow::new() else { return };
    win.set_theme_choice(theme);
    let base = folder.trim_end_matches('\\').to_string() + "\\";
    let shown = |p: &str| p.strip_prefix(&base).unwrap_or(p).to_string();
    let mut rows = vec![];
    let mut algo = SHA256;
    let list = match picked.as_slice() {
        [(p, false)] if is_list(crate::fileops::file_name(p)) => std::fs::read_to_string(p).ok().map(|t| (p.clone(), t)),
        _ => None,
    };
    if let Some((list, text)) = list {
        // a checksum list: every file it names, in its folder
        let dir = std::path::Path::new(&list).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let own = crate::fileops::file_name(&list).to_string();
        for (hex, name) in parse_list(&text, &own) {
            let a = algo_of(&hex).unwrap_or(SHA256);
            algo = a;
            let path = format!("{}\\{}", dir.trim_end_matches('\\'), name.replace('/', "\\"));
            let meta = std::fs::metadata(&path);
            let error = match &meta {
                Ok(m) if m.is_file() => None,
                _ => Some("not there".to_string()),
            };
            rows.push(Row { name: shown(&path), size: meta.map(|m| m.len()).unwrap_or(0), path, expected: Some((a, hex)), error });
        }
        win.set_status(SharedString::from(if rows.is_empty() { format!("{own} lists no checksums") } else { format!("Checking the files {own} lists") }));
    } else {
        let stop = AtomicBool::new(false);
        for (p, dir) in &picked {
            if *dir {
                let mut found = vec![];
                super::walk(p, &[], &stop, |f, d| if !d { found.push((f.path, f.size)) });
                found.sort();
                rows.extend(found.into_iter().map(|(path, size)| Row { name: shown(&path), path, size, expected: None, error: None }));
            } else {
                let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                rows.push(Row { name: shown(p), path: p.clone(), size, expected: None, error: None });
            }
        }
        // a checksum on the clipboard (copied from a download page): checked at once
        if let Some(hex) = crate::clipboard::text().and_then(|t| clean_hex(&t)) {
            if let Some(a) = algo_of(&hex) {
                algo = a;
                win.set_check(hex.into());
            }
        }
    }
    win.set_algo(algo as i32);
    win.on_algo_chosen(|a| {
        run(a.clamp(0, 3) as usize);
    });
    win.on_check_edited(|t| {
        if let Some(a) = clean_hex(&t).as_deref().and_then(algo_of) {
            let now = TOOL.with_borrow(|t| t.as_ref().map(|t| t.win.get_algo() as usize));
            if now != Some(a) {
                TOOL.with_borrow(|t| if let Some(t) = t { t.win.set_algo(a as i32) });
                run(a);
                return;
            }
        }
        show_rows();
    });
    win.on_copy(|i| {
        TOOL.with_borrow(|t| {
            let Some(t) = t else { return };
            if let Some(h) = t.done.get(&(i as usize, t.win.get_algo() as usize)) {
                crate::clipboard::set_text(h);
                t.win.set_status("Copied".into());
            }
        })
    });
    win.on_copy_all(|| {
        TOOL.with_borrow(|t| {
            let Some(t) = t else { return };
            let text = list_text(t);
            if !text.is_empty() && crate::clipboard::set_text(&text) {
                t.win.set_status(SharedString::from(format!("Copied {} lines", text.lines().count())));
            }
        })
    });
    win.on_save(save);
    win.on_cancel(close);
    super::show(&win, close);
    TOOL.with_borrow_mut(|t| {
        *t = Some(Sums { win, rows, done: HashMap::new(), folder, stop: Arc::default(), read: Arc::default(), total: 0, timer: slint::Timer::default(), token: 0 })
    });
    run(algo);
    with(|s, ui| crate::probe(s, ui));
}

pub fn close() {
    if let Some(t) = TOOL.take() {
        t.stop.store(true, Ordering::Relaxed);
        let _ = t.win.hide();
        crate::files::later(move || {
            drop(t.win);
            with(|s, ui| crate::probe(s, ui));
        });
    }
}

/// Reads what isn't known yet for algorithm `algo` (stopping the run before).
fn run(algo: usize) {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        t.stop.store(true, Ordering::Relaxed);
        t.stop = Arc::default();
        t.read = Arc::default();
        t.token += 1;
        let todo: Vec<(usize, String)> =
            t.rows.iter().enumerate().filter(|(i, r)| r.error.is_none() && !t.done.contains_key(&(*i, algo))).map(|(i, r)| (i, r.path.clone())).collect();
        t.total = todo.iter().map(|(i, _)| t.rows[*i].size).sum();
        if todo.is_empty() {
            t.timer.stop();
            t.win.set_busy(false);
            return;
        }
        t.win.set_busy(true);
        let (stop, read, token, total, n) = (t.stop.clone(), t.read.clone(), t.token, t.total, todo.len());
        let shown = read.clone();
        let win = t.win.as_weak();
        t.timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(250), move || {
            if let Some(w) = win.upgrade() {
                let r = shown.load(Ordering::Relaxed);
                w.set_status(SharedString::from(format!("Reading {} · {} of {}", crate::files::items(n), super::size(r), super::size(total))));
            }
        });
        std::thread::spawn(move || {
            for (i, path) in todo {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let got = hash_file(&path, algo, &read, &stop);
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || arrived(token, i, algo, got));
            }
            let _ = slint::invoke_from_event_loop(move || finished(token));
        });
    });
    show_rows();
}

fn arrived(token: u64, i: usize, algo: usize, got: Result<String, String>) {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t.as_mut().filter(|t| t.token == token) else { return };
        match got {
            Ok(h) => {
                t.done.insert((i, algo), h);
            }
            Err(e) => t.rows[i].error = Some(e),
        }
    });
    show_rows();
}

fn finished(token: u64) {
    TOOL.with_borrow_mut(|t| {
        let Some(t) = t.as_mut().filter(|t| t.token == token) else { return };
        t.timer.stop();
        t.win.set_busy(false);
    });
    show_rows();
    with(|s, ui| crate::probe(s, ui));
}

/// The rows as shown, and the status line (once reading's done) saying what matched.
fn show_rows() {
    TOOL.with_borrow(|t| {
        let Some(t) = t else { return };
        let algo = t.win.get_algo() as usize;
        let check = clean_hex(&t.win.get_check()).filter(|h| algo_of(h) == Some(algo));
        let mut matched = vec![];
        let (mut good, mut bad, mut missing) = (0, 0, 0);
        let rows: Vec<SumRow> = t
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let hash = t.done.get(&(i, algo)).cloned().unwrap_or_default();
                let mut state = 0;
                if let Some(e) = &r.error {
                    state = 3;
                    missing += 1;
                    return SumRow { name: r.name.as_str().into(), size: super::size(r.size).into(), hash: e.as_str().into(), state };
                }
                if !hash.is_empty() {
                    if let Some(c) = &check {
                        if *c == hash {
                            state = 1;
                            matched.push(r.name.clone());
                        }
                    } else if let Some((a, want)) = &r.expected {
                        if *a == algo {
                            state = if *want == hash { 1 } else { 2 };
                            if state == 1 { good += 1 } else { bad += 1 }
                        }
                    }
                }
                SumRow { name: r.name.as_str().into(), size: super::size(r.size).into(), hash: hash.into(), state }
            })
            .collect();
        if !t.win.get_busy() {
            let listed = t.rows.iter().any(|r| r.expected.is_some());
            let text = if check.is_some() {
                match matched.as_slice() {
                    [] => "Doesn't match any of these files".to_string(),
                    [one] => format!("Matches {one}"),
                    more => format!("Matches {} files", more.len()),
                }
            } else if listed {
                let mut parts = vec![];
                if good > 0 { parts.push(format!("{good} OK")) }
                if bad > 0 { parts.push(format!("{bad} don't match")) }
                if missing > 0 { parts.push(format!("{missing} missing")) }
                if bad == 0 && missing == 0 && good > 0 { format!("All {good} files match") } else { parts.join(" · ") }
            } else if !clean_hex(&t.win.get_check()).unwrap_or_default().is_empty() {
                "That isn't an MD5, SHA-1, SHA-256 or SHA-512 checksum".to_string()
            } else if t.rows.is_empty() {
                "No files".to_string()
            } else {
                format!("{} of {}", ALGOS[algo], crate::files::items(t.rows.len()))
            };
            t.win.set_status(text.into());
        }
        t.win.set_rows(ModelRc::new(VecModel::from(rows)));
    });
}

/// "hash *name" lines, for the algorithm shown (the files read so far).
fn list_text(t: &Sums) -> String {
    let algo = t.win.get_algo() as usize;
    t.rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| t.done.get(&(i, algo)).map(|h| line(h, &r.name)))
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// Save list: next to the files, as name.sha256 (one file) or checksums.sha256; never over a
/// file that's there.
fn save() {
    let saved = TOOL.with_borrow(|t| {
        let t = t.as_ref()?;
        let text = list_text(t);
        if text.is_empty() {
            return None;
        }
        let ext = ["md5", "sha1", "sha256", "sha512"][t.win.get_algo() as usize];
        let stem = match t.rows.as_slice() {
            [one] => crate::fileops::file_name(&one.path).to_string(),
            _ => "checksums".to_string(),
        };
        let dir = match t.rows.as_slice() {
            [one] => std::path::Path::new(&one.path).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or(t.folder.clone()),
            _ => t.folder.clone(),
        };
        let dir = dir.trim_end_matches('\\').to_string();
        let mut path = format!("{dir}\\{stem}.{ext}");
        let mut n = 2;
        while std::path::Path::new(&path).exists() {
            path = format!("{dir}\\{stem} ({n}).{ext}");
            n += 1;
        }
        Some((std::fs::write(&path, text + "\r\n").map(|_| path.clone()), t.win.as_weak()))
    });
    if let Some((r, w)) = saved {
        if let Some(w) = w.upgrade() {
            w.set_status(SharedString::from(match r {
                Ok(p) => format!("Saved {}", crate::fileops::file_name(&p)),
                Err(e) => format!("Couldn't save: {e}"),
            }));
        }
    }
}

/// For the probe.
pub fn probe_lines() -> String {
    TOOL.with_borrow(|t| match t {
        Some(t) => {
            let algo = t.win.get_algo() as usize;
            let rows: Vec<String> = t
                .rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let state = if r.error.is_some() { "missing".to_string() } else { t.done.get(&(i, algo)).cloned().unwrap_or_default() };
                    format!("{}={}", r.name, state)
                })
                .collect();
            format!("sums_open=1\nsums_busy={}\nsums_algo={}\nsums_rows={}\nsums_status={}\n", t.win.get_busy() as u8, ALGOS[algo], rows.join("|"), t.win.get_status())
        }
        None => "sums_open=0\n".into(),
    })
}

// ----- reading

/// A file's checksum by algorithm `algo` (lower-case hex), adding what's read to `read`.
fn hash_file(path: &str, algo: usize, read: &AtomicU64, stop: &AtomicBool) -> Result<String, String> {
    use std::io::Read;
    use windows_sys::Win32::Security::Cryptography::*;
    let handles = [BCRYPT_MD5_ALG_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_SHA512_ALG_HANDLE];
    let lens = [16usize, 20, 32, 64];
    let mut f = std::fs::File::open(path).map_err(|e| short_error(&e))?;
    let mut h: BCRYPT_HASH_HANDLE = std::ptr::null_mut();
    if unsafe { BCryptCreateHash(handles[algo], &mut h, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0) } != 0 {
        return Err("can't read".into());
    }
    let mut buf = vec![0u8; 1 << 20];
    let mut result = Ok(());
    loop {
        if stop.load(Ordering::Relaxed) {
            result = Err("stopped".to_string());
            break;
        }
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                unsafe { BCryptHashData(h, buf.as_ptr(), n as u32, 0) };
                read.fetch_add(n as u64, Ordering::Relaxed);
            }
            Err(e) => {
                result = Err(short_error(&e));
                break;
            }
        }
    }
    let mut out = vec![0u8; lens[algo]];
    unsafe {
        BCryptFinishHash(h, out.as_mut_ptr(), out.len() as u32, 0);
        BCryptDestroyHash(h);
    }
    result.map(|_| hex(&out))
}

fn short_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "not there".into(),
        std::io::ErrorKind::PermissionDenied => "can't open (in use or no access)".into(),
        _ => "can't read".into(),
    }
}

// ----- text (no Windows here: tested on its own)

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The algorithm a checksum of this many hex digits is.
pub fn algo_of(hex: &str) -> Option<usize> {
    match hex.len() {
        32 => Some(0),
        40 => Some(1),
        64 => Some(2),
        128 => Some(3),
        _ => None,
    }
}

/// A pasted checksum, as lower-case hex without spaces, dashes or colons (None: other text,
/// or empty).
pub fn clean_hex(text: &str) -> Option<String> {
    let t: String = text.trim().chars().filter(|c| !matches!(c, ' ' | '-' | ':' | '\t')).collect();
    (!t.is_empty() && t.len() <= 128 && t.chars().all(|c| c.is_ascii_hexdigit())).then(|| t.to_ascii_lowercase())
}

/// Checksum lists, by name: file.iso.sha256, *.md5, SHA256SUMS, CHECKSUMS.txt…
pub fn is_list(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    matches!(ext, "md5" | "sha1" | "sha256" | "sha512" | "md5sum" | "sha1sum" | "sha256sum" | "sha512sum")
        || ["sha256sums", "sha512sums", "sha1sums", "md5sums", "checksums"].iter().any(|p| n.starts_with(p))
}

/// The (hex, file name) pairs a checksum list holds: GNU ("hash  name", "hash *name"), BSD
/// ("SHA256 (name) = hash"), or just a hash, for the file the list is named after
/// ("x.iso.sha256" → "x.iso").
pub fn parse_list(text: &str, own_name: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in text.lines() {
        let l = line.trim().trim_start_matches('\u{feff}');
        if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
            continue;
        }
        // BSD: ALGO (name) = hash
        if let (Some(open), Some(eq)) = (l.find(" ("), l.rfind(") = ")) {
            if open < eq {
                if let Some(h) = clean_hex(&l[eq + 4..]).filter(|h| algo_of(h).is_some()) {
                    out.push((h, l[open + 2..eq].to_string()));
                    continue;
                }
            }
        }
        // GNU: hash, spaces, an optional * (binary) or space, the name
        let (h, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        let Some(h) = clean_hex(h).filter(|h| algo_of(h).is_some()) else { continue };
        let name = rest.trim_start_matches([' ', '\t']).trim_start_matches('*').trim_end();
        let name = if name.is_empty() {
            match own_name.rsplit_once('.') {
                Some((stem, _)) if !stem.is_empty() => stem.to_string(),
                _ => continue,
            }
        } else {
            name.to_string()
        };
        out.push((h, name));
    }
    out
}

/// One line of a list (forward slashes, as sha256sum writes them).
pub fn line(hex: &str, name: &str) -> String {
    format!("{hex} *{}", name.replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let gnu = "\u{feff}# made by sha256sum\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  abc.txt\n\
                   E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855 *sub/empty.bin\nnot a line\n";
        assert_eq!(
            parse_list(gnu, "SHA256SUMS"),
            [
                ("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string(), "abc.txt".to_string()),
                ("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string(), "sub/empty.bin".to_string())
            ]
        );
        let bsd = "MD5 (my file.iso) = 900150983cd24fb0d6963f7d28e17f72\n";
        assert_eq!(parse_list(bsd, "x.md5"), [("900150983cd24fb0d6963f7d28e17f72".to_string(), "my file.iso".to_string())]);
        assert_eq!(parse_list("900150983CD24FB0D6963F7D28E17F72\n", "disk.iso.md5"), [("900150983cd24fb0d6963f7d28e17f72".to_string(), "disk.iso".to_string())]);
        assert!(parse_list("12345 short\n", "a.md5").is_empty());
    }

    #[test]
    fn pasted() {
        assert_eq!(clean_hex(" 90:01:50:98 3C D2 "), Some("900150983cd2".into()));
        assert_eq!(clean_hex("hello"), None);
        assert_eq!(clean_hex(""), None);
        assert_eq!(algo_of(&"a".repeat(64)), Some(2));
        assert_eq!(algo_of("abc"), None);
        assert!(is_list("ubuntu.iso.sha256") && is_list("SHA256SUMS") && is_list("CHECKSUMS.txt") && is_list("x.MD5"));
        assert!(!is_list("notes.txt") && !is_list("sha.png"));
        assert_eq!(line("ab", r"sub\x.bin"), "ab *sub/x.bin");
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }

    #[test]
    fn reads() {
        let d = std::env::temp_dir().join(format!("burrow-sums-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("abc.txt");
        std::fs::write(&p, b"abc").unwrap();
        let p = p.to_string_lossy().into_owned();
        let (n, stop) = (AtomicU64::new(0), AtomicBool::new(false));
        assert_eq!(hash_file(&p, 0, &n, &stop).unwrap(), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hash_file(&p, 1, &n, &stop).unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hash_file(&p, 2, &n, &stop).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(hash_file(&p, 3, &n, &stop).unwrap().starts_with("ddaf35a193617aba"));
        assert_eq!(n.load(Ordering::Relaxed), 12);
        let _ = std::fs::remove_dir_all(&d);
    }
}
