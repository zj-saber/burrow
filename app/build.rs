fn main() {
    slint_build::compile("ui/main.slint").expect("the interface (ui/*.slint) has errors");
    // which build this is (About Burrow): "nightly <commit date> (<commit>)"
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
    let build = if hash.is_empty() { "nightly".to_string() } else { format!("nightly {date} ({hash})") };
    println!("cargo:rustc-env=BURROW_BUILD={build}");
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads");
}
