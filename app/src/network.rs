//! Network drives and network locations, as any Windows user has them: drives mapped to a
//! share (also the ones Windows remembers but can't reach right now), and the network
//! locations Explorer keeps (Add a network location: links in your Network Shortcuts folder).
//!
//! Nothing here waits on the network: the mappings come from Windows' own list, the locations
//! from small link files on your disk. Asking a share how full it is, or reconnecting it, can
//! wait a long time on a computer that's off: `space_within` gives up after a moment, and
//! reconnecting happens only on the thread that reads the folder.

use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

use windows_sys::Win32::NetworkManagement::WNet::*;

use crate::shell::wide;

/// The main window, for the sign-in box a reconnect may need (0: none yet).
pub static OWNER: AtomicIsize = AtomicIsize::new(0);

const ERROR_CONNECTION_UNAVAIL: u32 = 1201;
const ERROR_MORE_DATA: u32 = 234;

/// A drive mapped to a share: "Z:" and "\\server\share".
#[derive(Clone, Debug, PartialEq)]
pub struct Mapped {
    pub letter: char,
    pub remote: String,
}

/// The drives Windows remembers mapping (yours, kept between sign-ins), connected or not.
/// Read from Windows' list, not the network: quick.
pub fn remembered() -> Vec<Mapped> {
    let mut out = vec![];
    unsafe {
        let mut h = null_mut();
        if WNetOpenEnumW(RESOURCE_REMEMBERED, RESOURCETYPE_DISK, 0, null(), &mut h) != 0 {
            return out;
        }
        let mut buf = vec![0u64; 2048]; // 16 KB, aligned for NETRESOURCEW
        loop {
            let mut count = u32::MAX;
            let mut size = (buf.len() * 8) as u32;
            let r = WNetEnumResourceW(h, &mut count, buf.as_mut_ptr().cast(), &mut size);
            if r == ERROR_MORE_DATA {
                buf = vec![0u64; size as usize / 8 + 1];
                continue;
            }
            if r != 0 {
                break; // ERROR_NO_MORE_ITEMS, or a failure: what was read stands
            }
            let items = std::slice::from_raw_parts(buf.as_ptr() as *const NETRESOURCEW, count as usize);
            for n in items {
                let local = from_ptr(n.lpLocalName);
                let remote = from_ptr(n.lpRemoteName);
                let mut c = local.chars();
                if let (Some(letter), Some(':')) = (c.next(), c.next()) {
                    if letter.is_ascii_alphabetic() && !remote.is_empty() {
                        out.push(Mapped { letter: letter.to_ascii_uppercase(), remote });
                    }
                }
            }
        }
        WNetCloseEnum(h);
    }
    out.sort_by_key(|m| m.letter);
    out
}

fn from_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let n = (0..).take_while(|&k| *p.add(k) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

/// What a mapped drive ("Z:") points at, and whether it's connected right now: Some((remote,
/// connected)), or None for a drive that isn't a mapping. Asks Windows, not the server.
pub fn connection(letter: char) -> Option<(String, bool)> {
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    let r = unsafe { WNetGetConnectionW(wide(&format!("{letter}:")).as_ptr(), buf.as_mut_ptr(), &mut n) };
    let remote = || String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    match r {
        0 => Some((remote(), true)),
        ERROR_CONNECTION_UNAVAIL => Some((remote(), false)),
        _ => None,
    }
}

/// A mapped drive's name as Explorer gives it: "share (\\server) (Z:)".
pub fn drive_label(letter: char, remote: &str) -> String {
    let rest = remote.trim_start_matches('\\').trim_end_matches('\\');
    match rest.split_once('\\') {
        Some((server, share)) => {
            let share = share.rsplit('\\').next().unwrap_or(share);
            format!("{share} (\\\\{server}) ({letter}:)")
        }
        None if !rest.is_empty() => format!("{rest} ({letter}:)"),
        None => format!("Network Drive ({letter}:)"),
    }
}

/// A drive Windows remembers but can't reach ("Z:\" and the like, or a path on it): the share
/// it was mapped to. On a drive that's connected, or not a mapping: None.
pub fn disconnected(path: &str) -> Option<Mapped> {
    let b = path.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return None;
    }
    let letter = (b[0] as char).to_ascii_uppercase();
    let present = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() } & (1 << (letter as u8 - b'A')) != 0;
    if present {
        return match connection(letter) {
            Some((remote, false)) => Some(Mapped { letter, remote }),
            _ => None,
        };
    }
    remembered().into_iter().find(|m| m.letter == letter)
}

/// Connects a remembered drive again, as opening it in Explorer does: with the saved sign-in,
/// or (when the server wants one) Windows' sign-in box. Waits on the network: for a thread.
pub fn reconnect(m: &Mapped) -> Result<(), String> {
    let local = wide(&format!("{}:", m.letter));
    let remote = wide(&m.remote);
    let mut res: NETRESOURCEW = unsafe { std::mem::zeroed() };
    res.dwType = RESOURCETYPE_DISK;
    res.lpLocalName = local.as_ptr() as *mut u16;
    res.lpRemoteName = remote.as_ptr() as *mut u16;
    // a drive Windows lists as unavailable is still assigned: let it go first (it stays remembered)
    if connection(m.letter).is_some_and(|(_, on)| !on) {
        unsafe { WNetCancelConnection2W(local.as_ptr(), 0, 1) };
    }
    let mut r = unsafe { WNetAddConnection2W(&res, null(), null(), 0) };
    // 5 access denied, 86 bad password, 1326 bad user name or password, 1244 not signed in,
    // 2202 bad user name: Windows' sign-in box, then once more
    let owner = OWNER.load(Ordering::Relaxed);
    if [5, 86, 1326, 1244, 2202].contains(&r) && owner != 0 {
        r = unsafe { WNetAddConnection3W(owner as _, &res, null(), null(), CONNECT_INTERACTIVE | CONNECT_PROMPT) };
    }
    match r {
        0 | 85 => Ok(()), // 85: connected meanwhile
        1223 => Err("The sign-in was cancelled.".into()),
        _ => Err(format!("{} couldn't be reached: {}", m.remote, crate::shell::os_message(r))),
    }
}

/// How full a drive or share is, if it answers within `wait` (a computer that's off would
/// keep a thread waiting for half a minute: that thread is left to finish on its own).
pub fn space_within(path: &str, wait: Duration) -> Option<(u64, u64)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let path = path.to_string();
    std::thread::Builder::new().name("space".into()).spawn(move || {
        let _ = tx.send(crate::shell::disk_space(&path));
    }).ok()?;
    rx.recv_timeout(wait).ok().flatten()
}

/// Your network locations (Explorer's "Add a network location"): (name, folder). Shares and
/// web folders Windows opens as paths (\\server\share, \\server@SSL\DavWWWRoot…); FTP sites
/// and other places that aren't folders are left out. Reads small files on your disk.
pub fn locations() -> Vec<(String, String)> {
    let Some(dir) = crate::shell::net_hood() else { return vec![] };
    let Ok(entries) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out = vec![];
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        // a folder holding target.lnk (what the wizard makes), or a plain shortcut
        let (label, link) = if p.is_dir() {
            (name, p.join("target.lnk"))
        } else if name.to_lowercase().ends_with(".lnk") {
            (name[..name.len() - 4].to_string(), p)
        } else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&link) else { continue };
        if let Some(target) = link_target(&bytes).filter(|t| t.starts_with("\\\\")) {
            out.push((label, target));
        }
    }
    out.sort_by_key(|(n, _)| n.to_lowercase());
    out
}

/// Where a shortcut (.lnk) points: its saved path (a share, or a folder), read from the file
/// itself, so nothing is asked of the network. None when it doesn't name a path.
pub fn link_target(b: &[u8]) -> Option<String> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes(s.try_into().unwrap()));
    if u32_at(0)? != 0x4C {
        return None;
    }
    let flags = u32_at(0x14)?;
    let mut at = 0x4C;
    let mut id_list = None;
    if flags & 1 != 0 {
        let n = u16_at(at)? as usize;
        id_list = b.get(at + 2..at + 2 + n);
        at += 2 + n;
    }
    if flags & 2 != 0 && flags & 0x100 == 0 {
        if let Some(p) = link_info(b, at) {
            return Some(p);
        }
    }
    // no saved path: the item list, as Windows reads it (for a share, from its names)
    id_list.and_then(pidl_path)
}

/// The LinkInfo block at `at`: its local path, or its share and the rest of the path.
fn link_info(b: &[u8], at: usize) -> Option<String> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let size = u32_at(at)? as usize;
    let info = b.get(at..at + size)?;
    let head = u32_at(at + 4)? as usize;
    let lflags = u32_at(at + 8)?;
    let field = |k: usize| u32_at(at + 12 + 4 * k).map(|v| v as usize);
    let suffix = if head >= 0x24 { field(5).filter(|&o| o > 0).map(|o| utf16z(info, o)) } else { None }
        .or_else(|| field(3).filter(|&o| o > 0).map(|o| ansiz(info, o)))
        .unwrap_or_default();
    let join = |base: String| -> String {
        if suffix.is_empty() {
            base
        } else if base.ends_with('\\') {
            base + &suffix
        } else {
            format!("{base}\\{suffix}")
        }
    };
    if lflags & 1 != 0 {
        let local = if head >= 0x24 { field(4).filter(|&o| o > 0).map(|o| utf16z(info, o)) } else { None }
            .or_else(|| field(1).filter(|&o| o > 0).map(|o| ansiz(info, o)))
            .unwrap_or_default();
        if !local.is_empty() {
            return Some(join(local));
        }
    }
    if lflags & 2 != 0 {
        let o = field(2)?;
        let net = info.get(o..)?;
        let n32 = |k: usize| net.get(k..k + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize);
        let name_at = n32(8)?;
        let name = if name_at > 0x14 { n32(20).filter(|&u| u > 0).map(|u| utf16z(net, u)) } else { None }
            .unwrap_or_else(|| ansiz(net, name_at));
        if !name.is_empty() {
            return Some(join(name));
        }
    }
    None
}

fn ansiz(b: &[u8], at: usize) -> String {
    let s = b.get(at..).unwrap_or_default();
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    // the system's code page; plain ASCII (as share names nearly always are) reads the same
    String::from_utf8_lossy(&s[..n]).to_string()
}

fn utf16z(b: &[u8], at: usize) -> String {
    let s = b.get(at..).unwrap_or_default();
    let w: Vec<u16> = s.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&w)
}

fn pidl_path(list: &[u8]) -> Option<String> {
    use windows_sys::Win32::UI::Shell::SHGetPathFromIDListW;
    let mut owned = list.to_vec();
    owned.extend_from_slice(&[0, 0, 0, 0]); // ends with an empty item, whatever the file had
    let mut buf = [0u16; 1024];
    let ok = unsafe { SHGetPathFromIDListW(owned.as_ptr().cast(), buf.as_mut_ptr()) } != 0;
    let s = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    (ok && !s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shortcut with only a LinkInfo block naming a share (as Add a network location makes).
    fn share_link(share: &str, suffix: &str) -> Vec<u8> {
        let mut b = vec![0u8; 0x4C];
        b[0] = 0x4C;
        b[0x14] = 2; // HasLinkInfo
        // CommonNetworkRelativeLink: size, flags, NetNameOffset (0x14), DeviceNameOffset, provider
        let mut net = vec![];
        let name = [share.as_bytes(), &[0]].concat();
        for v in [0x14 + name.len() as u32, 0, 0x14, 0, 0x20000] {
            net.extend_from_slice(&v.to_le_bytes());
        }
        net.extend_from_slice(&name);
        let head = 0x1C;
        let suffix = [suffix.as_bytes(), &[0]].concat();
        let size = head + net.len() + suffix.len();
        let mut info = vec![];
        // size, header size, flags (2: network), VolumeID, LocalBasePath, NetLink, Suffix
        for v in [size, head, 2, 0, 0, head, head + net.len()] {
            info.extend_from_slice(&(v as u32).to_le_bytes());
        }
        info.extend_from_slice(&net);
        info.extend_from_slice(&suffix);
        b.extend_from_slice(&info);
        b
    }

    #[test]
    fn shares_from_links() {
        assert_eq!(link_target(&share_link("\\\\nas\\media", "")).as_deref(), Some("\\\\nas\\media"));
        assert_eq!(link_target(&share_link("\\\\nas\\media", "films\\2024")).as_deref(), Some("\\\\nas\\media\\films\\2024"));
        assert_eq!(link_target(b"not a link"), None);
        assert_eq!(link_target(&[0u8; 0x4C]), None);
    }

    #[test]
    fn names() {
        assert_eq!(drive_label('Z', "\\\\192.168.2.152\\root"), "root (\\\\192.168.2.152) (Z:)");
        assert_eq!(drive_label('Y', "\\\\nas\\media\\films"), "films (\\\\nas) (Y:)");
        assert_eq!(drive_label('X', ""), "Network Drive (X:)");
        assert!(disconnected("C:\\").is_none());
        assert!(disconnected("\\\\pc\\share").is_none());
    }
}
