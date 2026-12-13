//! rclone remotes (Google Drive, OneDrive, S3, SFTP…) as places: when rclone is installed,
//! each remote it knows (`rclone listremotes`) shows under Cloud in the sidebar and its folders
//! are browsed like any other, read only. The place is "::rclone:" + remote + ":" + path (with
//! / between names). Listing runs `rclone lsjson` on the listing's thread; a file opened is
//! copied alone to %TEMP%\burrow-rclone first. Nothing runs when rclone isn't installed.

use burrow_core::listing::Item;

pub const PREFIX: &str = "::rclone:";
const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_READONLY: u32 = 0x1;

/// The setting rclone_path (a copy that isn't installed anywhere), given at start.
static CHOSEN: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn set_path(path: String) {
    *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()) = path;
}

/// rclone.exe: the setting rclone_path, else on PATH or where winget, scoop and choco put it.
pub fn exe() -> Option<String> {
    let chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !chosen.is_empty() && std::path::Path::new(&chosen).is_file() {
        return Some(chosen);
    }
    static FOUND: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
            if let Some(l) = std::env::var_os("LOCALAPPDATA") {
                dirs.push(std::path::PathBuf::from(&l).join("Microsoft").join("WinGet").join("Links"));
            }
            if let Some(h) = std::env::var_os("USERPROFILE") {
                dirs.push(std::path::PathBuf::from(h).join("scoop").join("shims"));
            }
            dirs.push(r"C:\ProgramData\chocolatey\bin".into());
            dirs.push(r"C:\Program Files\rclone".into());
            dirs.push(r"C:\rclone".into());
            dirs.into_iter().map(|d| d.join("rclone.exe")).find(|p| p.is_file()).map(|p| p.to_string_lossy().to_string())
        })
        .clone()
}

/// The remotes rclone knows ("gdrive", "s3"…), none if it isn't installed. Runs rclone: on a thread.
pub fn remotes() -> Vec<String> {
    let Some(exe) = exe() else { return vec![] };
    let Some((out, _, true)) = crate::peekarchive::run(&exe, &["listremotes"], 10) else { return vec![] };
    // remotes other apps made for themselves (Ludusavi's save backups) aren't yours to browse
    out.lines().map(|l| l.trim().trim_end_matches(':').to_string()).filter(|l| !l.is_empty() && !l.to_lowercase().starts_with("ludusavi-")).collect()
}

/// The sidebar's entries for the remotes.
pub fn places() -> Vec<crate::shell::Place> {
    remotes()
        .into_iter()
        .map(|r| crate::shell::Place { label: format!("{r} (rclone)"), path: place(&r, ""), icon: crate::shell::network_icon(), used: None, eject: false, offline: false })
        .collect()
}

/// (remote, path inside with / between names).
pub fn of_place(path: &str) -> Option<(String, String)> {
    let rest = path.strip_prefix(PREFIX)?;
    let (remote, inner) = rest.split_once(':')?;
    (!remote.is_empty()).then(|| (remote.to_string(), inner.replace('\\', "/").trim_matches('/').to_string()))
}

pub fn place(remote: &str, inner: &str) -> String {
    format!("{PREFIX}{remote}:{}", inner.replace('\\', "/").trim_matches('/'))
}

/// One spelling for each place ("gd:docs/a", never "gd:\docs\a").
pub fn canonical(path: String) -> String {
    match of_place(&path) {
        Some((r, i)) => place(&r, &i),
        None => path,
    }
}

/// Up: the folder above, or from a remote's top, Home.
pub fn up_of(path: &str) -> Option<String> {
    let (remote, inner) = of_place(path)?;
    if inner.is_empty() {
        return Some(crate::home::HOME.to_string());
    }
    Some(place(&remote, inner.rsplit_once('/').map_or("", |(p, _)| p)))
}

/// "gdrive" at the top, else the last folder's name.
pub fn display_name(path: &str) -> Option<String> {
    let (remote, inner) = of_place(path)?;
    Some(inner.rsplit('/').next().filter(|n| !n.is_empty()).map_or(remote, str::to_string))
}

/// The name a place has in its parent's list.
pub fn leaf(path: &str) -> Option<String> {
    display_name(path)
}

/// A folder's items. Runs rclone (it may go over the network): on a thread.
pub fn items(remote: &str, inner: &str) -> Result<Vec<Item>, String> {
    let exe = exe().ok_or("rclone isn't installed")?;
    let spec = format!("{remote}:{inner}");
    match crate::peekarchive::run(&exe, &["lsjson", "--no-mimetype", "--", &spec], 120) {
        Some((out, _, true)) => parse(&out),
        Some((_, err, false)) => Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("rclone couldn't list this folder").trim().to_string()),
        None => Err("rclone took too long to answer".into()),
    }
}

/// `rclone lsjson`'s answer as items.
pub fn parse(json: &str) -> Result<Vec<Item>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let list = v.as_array().ok_or("rclone's answer wasn't a list")?;
    Ok(list
        .iter()
        .filter_map(|e| {
            let name = e.get("Name")?.as_str()?.to_string();
            let dir = e.get("IsDir").and_then(|d| d.as_bool()).unwrap_or(false);
            let size = e.get("Size").and_then(|s| s.as_i64()).filter(|&n| n > 0).unwrap_or(0) as u64;
            let mtime = e.get("ModTime").and_then(|t| t.as_str()).and_then(unix_time).unwrap_or(0.0);
            Some(Item { name, attrs: if dir { ATTR_DIRECTORY } else { ATTR_READONLY }, size: if dir { 0 } else { size }, mtime, ctime: mtime, atime: mtime })
        })
        .collect())
}

/// "2024-05-01T12:34:56.123Z" or "…+02:00" as seconds since 1970.
pub fn unix_time(t: &str) -> Option<f64> {
    let num = |s: &str| s.parse::<i64>().ok();
    let (date, rest) = t.split_once('T')?;
    let mut d = date.split('-');
    let (y, m, day) = (num(d.next()?)?, num(d.next()?)?, num(d.next()?)?);
    let (clock, offset) = match rest.find(['Z', '+', '-']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "Z"),
    };
    let mut c = clock.split(':');
    let (hh, mm) = (num(c.next()?)?, num(c.next()?)?);
    let ss: f64 = c.next().unwrap_or("0").parse().ok()?;
    let off = if offset == "Z" || offset.is_empty() {
        0
    } else {
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let (oh, om) = offset[1..].split_once(':').unwrap_or((&offset[1..], "0"));
        sign * (num(oh)? * 3600 + num(om)? * 60)
    };
    // days from 1970-01-01 (Howard Hinnant's days_from_civil)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some((days * 86400 + hh * 3600 + mm * 60 - off) as f64 + ss)
}

/// A file opened from a remote: copied alone to %TEMP%\burrow-rclone\<n>\, then opened from
/// there. On a thread.
pub fn fetch(remote: &str, inner_file: &str) -> Result<String, String> {
    let exe = exe().ok_or("rclone isn't installed")?;
    let inner = inner_file.replace('\\', "/");
    let name = inner.rsplit('/').next().unwrap_or(&inner).to_string();
    let mut h: u64 = 1469598103934665603;
    for b in remote.bytes().chain(inner.bytes()) {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    let dir = std::env::temp_dir().join("burrow-rclone").join(format!("{h:016x}"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join(&name);
    let to = out.to_string_lossy().to_string();
    match crate::peekarchive::run(&exe, &["copyto", "--", &format!("{remote}:{inner}"), &to], 3600) {
        Some((_, _, true)) if out.is_file() => Ok(to),
        Some((_, err, _)) => Err(format!("Couldn't download {name}: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim())),
        None => Err(format!("Downloading {name} took too long")),
    }
}

/// What was downloaded to open, a day or more ago.
pub fn clean() {
    let Ok(dir) = std::fs::read_dir(std::env::temp_dir().join("burrow-rclone")) else { return };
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
        assert_eq!(of_place("::rclone:gd:"), Some(("gd".into(), "".into())));
        assert_eq!(of_place("::rclone:gd:docs\\a"), Some(("gd".into(), "docs/a".into())));
        assert_eq!(canonical("::rclone:gd:\\docs\\a\\".into()), "::rclone:gd:docs/a");
        assert_eq!(up_of("::rclone:gd:docs/a").as_deref(), Some("::rclone:gd:docs"));
        assert_eq!(up_of("::rclone:gd:docs").as_deref(), Some("::rclone:gd:"));
        assert_eq!(up_of("::rclone:gd:").as_deref(), Some(crate::home::HOME));
        assert_eq!(display_name("::rclone:gd:").as_deref(), Some("gd"));
        assert_eq!(display_name("::rclone:gd:docs/a").as_deref(), Some("a"));
    }

    #[test]
    fn listing() {
        let j = r#"[{"Path":"a.txt","Name":"a.txt","Size":12,"ModTime":"2024-05-01T12:00:00.5Z","IsDir":false},
                   {"Path":"sub","Name":"sub","Size":-1,"ModTime":"2024-05-01T14:00:00+02:00","IsDir":true}]"#;
        let v = parse(j).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].name.as_str(), v[0].size, v[0].is_dir()), ("a.txt", 12, false));
        assert_eq!((v[1].name.as_str(), v[1].size, v[1].is_dir()), ("sub", 0, true));
        assert_eq!(v[0].mtime, 1714564800.5);
        assert_eq!(v[1].mtime, 1714564800.0);
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0.0));
    }
}
