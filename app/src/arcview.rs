//! Archives as folders: a .zip, .7z, .rar, .cab or tar archive opens inside Burrow (setting
//! browse_archives) and its folders are browsed like any other, read only. The place is
//! "::arc:" + the archive + "|" + the folder inside ("" at its top). The listing is read once
//! (the zip's central directory, else 7-Zip / NanaZip or Windows' tar.exe, as the preview does)
//! and kept while you stay in that archive. A file opened from inside is unpacked alone into
//! %TEMP%\burrow-archives and opened from there.

use std::collections::BTreeMap;
use std::sync::Mutex;

use burrow_core::listing::Item;

pub const PREFIX: &str = "::arc:";
const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_READONLY: u32 = 0x1;

/// Archives Burrow opens as folders (others, such as .msi, .iso or .epub, keep their own app).
const BROWSED: &[&str] = &["zip", "7z", "rar", "cab", "cbz", "cbr", "cb7"];
const TAR_SUFFIXES: &[&str] = &[".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz", ".tbz2", ".tar.xz", ".txz", ".tar.zst", ".tzst"];

pub fn is_browsed(name: &str) -> bool {
    let n = name.to_lowercase();
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    BROWSED.contains(&ext) || TAR_SUFFIXES.iter().any(|s| n.ends_with(s))
}

/// (archive, folder inside with \ between names).
pub fn of_place(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix(PREFIX)?;
    let (archive, inner) = rest.split_once('|').unwrap_or((rest, ""));
    (!archive.is_empty()).then(|| (archive, inner.trim_matches('\\')))
}

/// One spelling for each place inside an archive ("|docs", never "|\\docs").
pub fn canonical(path: String) -> String {
    match of_place(&path) {
        Some((archive, inner)) => place(archive, inner),
        None => path,
    }
}

pub fn place(archive: &str, inner: &str) -> String {
    format!("{PREFIX}{archive}|{}", inner.trim_matches('\\'))
}

/// The name a place inside has in its parent's list: the archive's own name at its top, else the
/// last folder's.
pub fn leaf(path: &str) -> Option<String> {
    let (archive, inner) = of_place(path)?;
    Some(match inner.rsplit('\\').next().filter(|n| !n.is_empty()) {
        Some(last) => last.to_string(),
        None => crate::folder::display_name(archive),
    })
}

/// Up from a place inside: its parent inside, or from the top the archive's own folder.
pub fn up_of(path: &str) -> Option<String> {
    let (archive, inner) = of_place(path)?;
    if inner.is_empty() {
        return crate::folder::parent(archive);
    }
    Some(place(archive, inner.rsplit_once('\\').map_or("", |(p, _)| p)))
}

/// "pack.zip" at the top, "pack.zip › docs" inside.
pub fn display_name(path: &str) -> Option<String> {
    let (archive, inner) = of_place(path)?;
    let name = crate::folder::display_name(archive);
    Some(match inner.rsplit('\\').next().filter(|n| !n.is_empty()) {
        Some(last) => format!("{name} › {last}"),
        None => name,
    })
}

/// The archive's tree: folder (lowercase, \ between) -> its items.
type Tree = BTreeMap<String, Vec<Item>>;

/// The last archive read: its path and modified time, and its tree.
static CACHE: Mutex<Option<(String, std::time::SystemTime, std::sync::Arc<Tree>)>> = Mutex::new(None);

fn tree(archive: &str) -> Result<std::sync::Arc<Tree>, String> {
    let mtime = std::fs::metadata(archive).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    if let Some((p, t, tree)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && p.eq_ignore_ascii_case(archive)
        && *t == mtime
    {
        return Ok(tree.clone());
    }
    let listing = crate::peekarchive::read_all(archive).ok_or("Burrow can't read this archive")?;
    if !listing.error.is_empty() && listing.entries.is_empty() {
        return Err(listing.error);
    }
    let tree = std::sync::Arc::new(build(&listing.entries));
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((archive.to_string(), mtime, tree.clone()));
    Ok(tree)
}

/// Folders implied by paths count as folders; each folder lists its own items once.
fn build(entries: &[(String, u64, bool)]) -> Tree {
    let mut tree: Tree = BTreeMap::new();
    let mut seen: std::collections::HashSet<String> = Default::default();
    tree.insert(String::new(), vec![]);
    let mut add = |tree: &mut Tree, parent: &str, name: &str, size: u64, dir: bool| {
        let key = if parent.is_empty() { name.to_lowercase() } else { format!("{}\\{}", parent.to_lowercase(), name.to_lowercase()) };
        if !seen.insert(key.clone()) {
            return;
        }
        let attrs = if dir { ATTR_DIRECTORY } else { ATTR_READONLY };
        tree.entry(parent.to_lowercase()).or_default().push(Item { name: name.to_string(), attrs, size, mtime: 0.0, ctime: 0.0, atime: 0.0 });
        if dir {
            tree.entry(key).or_default();
        }
    };
    for (path, size, is_dir) in entries {
        let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
        for i in 0..parts.len() {
            let parent = parts[..i].join("\\");
            let last = i + 1 == parts.len();
            add(&mut tree, &parent, parts[i], if last { *size } else { 0 }, !last || *is_dir);
        }
    }
    tree
}

/// The items of a folder inside the archive. Touches the disk: on a thread.
pub fn items(archive: &str, inner: &str) -> Result<Vec<Item>, String> {
    let tree = tree(archive)?;
    tree.get(&inner.to_lowercase()).cloned().ok_or_else(|| format!("{inner} isn't in this archive"))
}

/// A file inside an archive opened: it alone is unpacked to %TEMP%\burrow-archives\<n>\ and
/// opened from there. On a thread; the result says where it went (or why it couldn't).
pub fn extract_one(archive: &str, inner_file: &str) -> Result<String, String> {
    let inner = inner_file.trim_matches('\\');
    let name = inner.rsplit('\\').next().unwrap_or(inner);
    let mut h: u64 = 1469598103934665603;
    for b in archive.to_lowercase().bytes().chain(inner.to_lowercase().bytes()) {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    let dir = std::env::temp_dir().join("burrow-archives").join(format!("{h:016x}"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join(name);
    let d = dir.to_string_lossy().to_string();
    let slash = inner.replace('\\', "/");
    let ok = match crate::peekarchive::seven_zip() {
        Some(exe) => crate::peekarchive::run(&exe, &["e", "-y", "-pBURROW_NO_PASSWORD", &format!("-o{d}"), "--", archive, inner], 120)
            .is_some_and(|(_, _, ok)| ok),
        None => {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            // tar keeps the folders inside: unpack, then move the file up
            let ran = crate::peekarchive::run(&format!(r"{root}\System32\tar.exe"), &["-xf", archive, "-C", &d, &slash], 120).is_some_and(|(_, _, ok)| ok);
            let nested = dir.join(inner);
            if ran && nested != out && nested.is_file() {
                let _ = std::fs::rename(&nested, &out);
            }
            ran
        }
    };
    if ok && out.is_file() {
        Ok(out.to_string_lossy().to_string())
    } else {
        Err(format!("Couldn't unpack {name} (a password or an unknown kind of archive?)"))
    }
}

/// What was unpacked to open, a day or more ago (never anything of yours; a file opened lately
/// may still be open in its app, maybe from another Burrow window).
pub fn clean() {
    let Ok(dir) = std::fs::read_dir(std::env::temp_dir().join("burrow-archives")) else { return };
    let day = std::time::Duration::from_secs(24 * 3600);
    for e in dir.flatten() {
        if e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        assert_eq!(of_place("::arc:C:\\a.zip|"), Some(("C:\\a.zip", "")));
        assert_eq!(of_place("::arc:C:\\a.zip|x\\y"), Some(("C:\\a.zip", "x\\y")));
        assert_eq!(of_place("::arc:C:\\a.zip|x\\y\\"), Some(("C:\\a.zip", "x\\y")));
        assert_eq!(place("C:\\a.zip", "x\\"), "::arc:C:\\a.zip|x");
        assert_eq!(canonical("::arc:C:\\a.zip|\\x".into()), "::arc:C:\\a.zip|x");
        assert_eq!(up_of("::arc:C:\\d\\a.zip|x\\y").as_deref(), Some("::arc:C:\\d\\a.zip|x"));
        assert_eq!(up_of("::arc:C:\\d\\a.zip|x").as_deref(), Some("::arc:C:\\d\\a.zip|"));
        assert!(is_browsed("A.ZIP") && is_browsed("x.tar.gz") && !is_browsed("setup.msi") && !is_browsed("b.epub"));
    }

    #[test]
    fn tree_from_paths() {
        let t = build(&[("docs/a.txt".into(), 5, false), ("docs/sub/b.txt".into(), 7, false), ("top.md".into(), 1, false), ("empty/".into(), 0, true)]);
        let names = |k: &str| t[k].iter().map(|i| (i.name.clone(), i.is_dir())).collect::<Vec<_>>();
        assert_eq!(names(""), [("docs".into(), true), ("top.md".into(), false), ("empty".into(), true)]);
        assert_eq!(names("docs"), [("a.txt".into(), false), ("sub".into(), true)]);
        assert_eq!(names("docs\\sub"), [("b.txt".into(), false)]);
        assert!(t["empty"].is_empty());
    }
}
