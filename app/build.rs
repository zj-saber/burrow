fn main() {
    slint_build::compile("ui/main.slint").expect("the interface (ui/*.slint) has errors");
    // which build this is (About Burrow): "nightly <commit date> (<commit>)", or for a stable
    // release (build.ps1 stable) "<version> (<commit>)"
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let (date, hash) = (git(&["log", "-1", "--format=%cs"]), git(&["rev-parse", "--short", "HEAD"]));
    let stable = std::env::var("BURROW_CHANNEL").is_ok_and(|c| c == "stable");
    let lite = std::env::var("CARGO_FEATURE_LITE").is_ok();
    let version = if stable {
        std::env::var("CARGO_PKG_VERSION").unwrap()
    } else if lite {
        format!("lite nightly {date}").trim().to_string()
    } else {
        format!("nightly {date}").trim().to_string()
    };
    let build = if hash.is_empty() { version.clone() } else { format!("{version} ({hash})") };
    println!("cargo:rustc-env=BURROW_BUILD={build}");
    // Settings ▸ Apps shows this; a stable build follows stable releases only
    println!("cargo:rustc-env=BURROW_VERSION={version}");
    println!("cargo:rustc-env=BURROW_STABLE={}", if stable { "1" } else { "" });
    println!("cargo:rerun-if-env-changed=BURROW_CHANNEL");
    // for the update check: this build's commit and when it was made
    println!("cargo:rustc-env=BURROW_COMMIT={}", git(&["rev-parse", "HEAD"]));
    println!("cargo:rustc-env=BURROW_COMMIT_TIME={}", git(&["log", "-1", "--format=%ct"]));
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads");
    icon(if stable { "burrow.ico" } else { "burrow-nightly.ico" });
}

/// The icon (assets\burrow.ico, or for nightlies burrow-nightly.ico: the folder in dark blue) as the exe's first icon group. Written as a .res file
/// here (no resource compiler needed); the linker (rust-lld) takes .res files as they are.
fn icon(name: &str) {
    let ico = std::fs::read(format!("../assets/{name}")).expect("the icon in assets");
    println!("cargo:rerun-if-changed=../assets/{name}");
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let dword = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]);
    let mut res: Vec<u8> = vec![];
    // one resource: its header (type and name as numbers), then its data padded to 4 bytes
    let mut add = |kind: u16, id: u16, flags: u16, data: &[u8]| {
        res.extend((data.len() as u32).to_le_bytes());
        res.extend(32u32.to_le_bytes());
        for w in [0xFFFF, kind, 0xFFFF, id] {
            res.extend(u16::to_le_bytes(w));
        }
        res.extend(0u32.to_le_bytes()); // data version
        res.extend(flags.to_le_bytes());
        res.extend(0x0409u16.to_le_bytes()); // language
        res.extend([0u8; 8]); // version, characteristics
        res.extend(data);
        while res.len() % 4 != 0 {
            res.push(0);
        }
    };
    add(0, 0, 0, &[]); // a .res file starts with an empty one
    let count = word(4) as usize;
    let mut group = vec![0, 0, 1, 0];
    group.extend((count as u16).to_le_bytes());
    for i in 0..count {
        let e = 6 + 16 * i;
        let (size, offset) = (dword(e + 8) as usize, dword(e + 12) as usize);
        add(3, (i + 1) as u16, 0x1010, &ico[offset..offset + size]); // RT_ICON
        group.extend(&ico[e..e + 12]);
        group.extend(((i + 1) as u16).to_le_bytes());
    }
    add(14, 1, 0x1030, &group); // RT_GROUP_ICON
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("burrow.res");
    std::fs::write(&out, res).expect("writing burrow.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
