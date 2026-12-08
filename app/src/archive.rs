//! Extract here / Extract to "name\" / Add to archive, through whichever archiver is
//! installed: 7-Zip or NanaZip first (their own window shows progress and asks about
//! passwords and overwrites), then WinRAR, then Windows' own tar.exe (no window: Burrow runs
//! it in the background). As in the Python app.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use crate::fileops::{exists, file_name, free_name, parent_of};
use burrow_core::walk::join;

const NO_WINDOW: u32 = 0x0800_0000;

const EXTRACTABLE: &[&str] = &[
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "tzst", "lz", "lzma", "iso", "cab", "wim", "cbz", "cbr",
    "cb7", "001", "arj", "lzh", "lha", "z", "taz",
];
/// 7-Zip would only show the inner .tar for these
const TAR_SUFFIXES: &[&str] =
    &[".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz", ".tbz2", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.lz", ".taz"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    SevenZip,
    WinRar,
    Tar,
}

fn on_path(exe: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file()).map(|p| p.to_string_lossy().to_string())
}

fn first(names: &[&str], folders: &[(&str, &str)]) -> Option<String> {
    names.iter().find_map(|n| on_path(n)).or_else(|| {
        ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var(v).ok()).find_map(|base| {
            folders.iter().map(|(f, e)| format!("{base}\\{f}\\{e}")).find(|p| Path::new(p).is_file())
        })
    })
}

static TOOL: OnceLock<Option<(Kind, String)>> = OnceLock::new();

fn find() -> Option<(Kind, String)> {
    if let Some(p) = first(&["7zG.exe", "NanaZipG.exe"], &[("7-Zip", "7zG.exe"), ("NanaZip", "NanaZipG.exe")]) {
        return Some((Kind::SevenZip, p));
    }
    if let Some(p) = first(&["WinRAR.exe"], &[("WinRAR", "WinRAR.exe")]) {
        return Some((Kind::WinRar, p));
    }
    system_tar().map(|p| (Kind::Tar, p))
}

/// Windows' own tar.exe (bsdtar: knows zip). Not whichever tar is on PATH: Git's GNU tar
/// reads "C:" as a remote host.
fn system_tar() -> Option<String> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let p = format!(r"{root}\System32\tar.exe");
    Path::new(&p).is_file().then_some(p)
}

/// The archiver to use (looked for once; call it early on a background thread).
pub fn tool() -> Option<(Kind, String)> {
    TOOL.get_or_init(find).clone()
}

/// The archiver if it has been looked for already (never waits).
pub fn found() -> Option<(Kind, String)> {
    TOOL.get().cloned().flatten()
}

pub fn is_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    TAR_SUFFIXES.iter().any(|s| n.ends_with(s)) || n.rsplit_once('.').is_some_and(|(_, ext)| EXTRACTABLE.contains(&ext))
}

/// photos.zip -> photos, backup.tar.gz -> backup, disk.part1.rar -> disk.
pub fn folder_name(archive: &str) -> String {
    let name = file_name(archive);
    let low = name.to_lowercase();
    if let Some(s) = TAR_SUFFIXES.iter().find(|s| low.ends_with(*s)) {
        let base = &name[..name.len() - s.len()];
        return if base.is_empty() { name.to_string() } else { base.to_string() };
    }
    let mut base = name.rsplit_once('.').map(|(b, _)| b).unwrap_or(name);
    if let Some((b, last)) = base.rsplit_once('.') {
        if last.to_lowercase().starts_with("part") {
            base = b;
        }
    }
    if base.is_empty() { name.to_string() } else { base.to_string() }
}

/// Add to archive's name: the item's own name, or its folder's name for several.
pub fn archive_name(paths: &[String], first_is_dir: bool) -> String {
    match paths {
        [one] if first_is_dir => file_name(one).to_string(),
        [one] => {
            let n = file_name(one);
            n.rsplit_once('.').map(|(b, _)| b).filter(|b| !b.is_empty()).unwrap_or(n).to_string()
        }
        _ => {
            let f = file_name(parent_of(&paths[0]));
            if f.is_empty() || f.ends_with(':') { "Archive".into() } else { f.to_string() }
        }
    }
}

/// What starting an archiver means: a program with its own window (watched until it exits),
/// or tar.exe jobs run without a window.
pub enum Start {
    Window(Vec<(String, Vec<String>, String)>),
    Hidden(Box<dyn FnOnce() -> Vec<String> + Send>),
}

pub fn extract_plan(kind: Kind, exe: &str, archives: &[String], to_folder: bool) -> Start {
    let parent = parent_of(&archives[0]).to_string();
    match kind {
        Kind::SevenZip => {
            // 7-Zip: * is the archive's name; -an -ai!: several archives in one go;
            // -snz: the files keep the archive's "downloaded from the internet" mark
            let out = if to_folder { join(&parent, "*") } else { parent.clone() };
            let mut args = vec!["x".to_string(), "-an".to_string()];
            args.extend(archives.iter().map(|a| format!("-ai!{}", file_name(a))));
            args.push("-snz".into());
            args.push(format!("-o{out}"));
            Start::Window(vec![(exe.to_string(), args, parent)])
        }
        Kind::WinRar => Start::Window(
            archives
                .iter()
                .map(|a| {
                    let dest = if to_folder { join(&parent, &folder_name(a)) } else { parent.clone() };
                    (exe.to_string(), vec!["x".into(), a.clone(), format!("{dest}\\")], parent.clone())
                })
                .collect(),
        ),
        Kind::Tar => {
            let (exe, archives) = (exe.to_string(), archives.to_vec());
            Start::Hidden(Box::new(move || {
                let mut errors = vec![];
                for a in &archives {
                    let dest = if to_folder { join(&parent, &folder_name(a)) } else { parent.clone() };
                    let _ = std::fs::create_dir_all(&dest);
                    match Command::new(&exe).args(["-xf", a, "-C", &dest]).creation_flags(NO_WINDOW).stdin(Stdio::null()).output() {
                        Ok(o) if o.status.success() => propagate_zone(&exe, a, &dest),
                        Ok(o) => errors.push(format!("{}: {}", file_name(a), String::from_utf8_lossy(&o.stderr).trim().chars().take(200).collect::<String>())),
                        Err(e) => errors.push(format!("{}: {e}", file_name(a))),
                    }
                }
                errors
            }))
        }
    }
}

pub fn compress_plan(kind: Kind, exe: &str, paths: &[String], first_is_dir: bool) -> Start {
    let parent = parent_of(&paths[0]).to_string();
    let target = free_name(&parent, &format!("{}.zip", archive_name(paths, first_is_dir)), false, false, false, exists);
    let names: Vec<String> = paths.iter().map(|p| file_name(p).to_string()).collect();
    match kind {
        Kind::SevenZip => {
            let mut args = vec!["a".into(), "-ad".into(), "-tzip".into(), target, "--".into()];
            args.extend(names);
            Start::Window(vec![(exe.to_string(), args, parent)])
        }
        Kind::WinRar => {
            let mut args = vec!["a".into(), "-afzip".into(), "-ep1".into(), target, "--".into()];
            args.extend(paths.iter().cloned());
            Start::Window(vec![(exe.to_string(), args, parent)])
        }
        Kind::Tar => {
            let exe = exe.to_string();
            Start::Hidden(Box::new(move || {
                let mut args = vec!["-a".to_string(), "-cf".into(), target];
                args.extend(names);
                match Command::new(&exe).args(&args).current_dir(&parent).creation_flags(NO_WINDOW).stdin(Stdio::null()).output() {
                    Ok(o) if o.status.success() => vec![],
                    Ok(o) => vec![String::from_utf8_lossy(&o.stderr).trim().chars().take(200).collect()],
                    Err(e) => vec![e.to_string()],
                }
            }))
        }
    }
}

/// tar.exe doesn't pass on the Mark-of-the-Web: each extracted file gets the archive's
/// Zone.Identifier, so Windows still warns before running something from the internet.
fn propagate_zone(tar: &str, archive: &str, dest: &str) {
    let Ok(zone) = std::fs::read(format!("{archive}:Zone.Identifier")) else { return };
    let Ok(o) = Command::new(tar).args(["-tf", archive]).creation_flags(NO_WINDOW).stdin(Stdio::null()).output() else { return };
    for name in String::from_utf8_lossy(&o.stdout).lines() {
        let name = name.replace('/', "\\");
        if name.split('\\').any(|part| part == "..") || name.starts_with('\\') || name.contains(':') {
            continue; // never outside the destination
        }
        let p = join(dest, &name);
        if Path::new(&p).is_file() {
            let _ = std::fs::write(format!("{p}:Zone.Identifier"), &zone);
        }
    }
}

/// Starts a program with its own window.
pub fn spawn(exe: &str, args: &[String], cwd: &str) -> std::io::Result<Child> {
    Command::new(exe).args(args).current_dir(cwd).stdin(Stdio::null()).spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(is_archive("Photos.ZIP") && is_archive("b.tar.gz") && is_archive("x.7z"));
        assert!(!is_archive("setup.msi") && !is_archive("notes.txt") && !is_archive("zip"));
        assert_eq!(folder_name("C:\\d\\photos.zip"), "photos");
        assert_eq!(folder_name("C:\\d\\backup.tar.gz"), "backup");
        assert_eq!(folder_name("C:\\d\\disk.part1.rar"), "disk");
        assert_eq!(folder_name("C:\\d\\my.notes.7z"), "my.notes");
        assert_eq!(archive_name(&["C:\\d\\report.pdf".into()], false), "report");
        assert_eq!(archive_name(&["C:\\d\\Folder".into()], true), "Folder");
        assert_eq!(archive_name(&["C:\\d\\a".into(), "C:\\d\\b".into()], false), "d");
        assert_eq!(archive_name(&["C:\\a".into(), "C:\\b".into()], false), "Archive");
        let Start::Window(cmds) = extract_plan(Kind::SevenZip, "7zG.exe", &["C:\\d\\a.zip".into(), "C:\\d\\b.zip".into()], true) else { panic!() };
        assert_eq!(cmds[0].1, ["x", "-an", "-ai!a.zip", "-ai!b.zip", "-snz", "-oC:\\d\\*"]);
        assert_eq!(cmds[0].2, "C:\\d");
    }

    /// Windows' own tar.exe: compress, then extract into a folder named after the archive.
    #[test]
    fn tar_round_trip() {
        let Some(tar) = system_tar() else { return };
        let d = std::env::temp_dir().join(format!("burrow-archive-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("stuff")).unwrap();
        std::fs::write(d.join("stuff").join("inside.txt"), "hello").unwrap();
        let dir = d.to_string_lossy().to_string();
        let Start::Hidden(job) = compress_plan(Kind::Tar, &tar, &[join(&dir, "stuff")], true) else { panic!() };
        let errors = job();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(exists(&join(&dir, "stuff.zip")));
        std::fs::remove_dir_all(d.join("stuff")).unwrap();
        let Start::Hidden(job) = extract_plan(Kind::Tar, &tar, &[join(&dir, "stuff.zip")], true) else { panic!() };
        let errors = job();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(std::fs::read_to_string(d.join("stuff").join("stuff").join("inside.txt")).unwrap(), "hello");
        let _ = std::fs::remove_dir_all(&d);
    }
}
