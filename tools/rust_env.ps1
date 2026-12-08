# Dot-source before building a Rust app crate (app\, proto\):  . tools\rust_env.ps1 <target-dir-name>
#
# Uses only Rust's own tools (no MinGW or Visual Studio install), with two fixes for the GNU
# toolchain:
# - newer Windows crates link with "raw-dylib", which needs dlltool; the bundled GNU one needs
#   an assembler that isn't shipped, so LLVM's (llvm-ar run under the name dlltool, from the
#   llvm-tools component) is used instead;
# - GNU ld mixes those import libraries badly with MinGW's (some imports are never filled in,
#   and the app crashes at its first call), so rust-lld does the linking.
# The build goes to %LOCALAPPDATA%\Temp\<name>: this repo's folder is too deep for some tools.
param([string]$TargetName = "bapp")
$tc = & rustup run stable rustc --print sysroot
$bin = Join-Path $tc "lib\rustlib\x86_64-pc-windows-gnu\bin"
if (-not (Test-Path (Join-Path $bin "llvm-ar.exe"))) { rustup component add llvm-tools | Out-Null }
$dt = Join-Path $env:LOCALAPPDATA "Temp\bdt"
New-Item -ItemType Directory -Force $dt | Out-Null
Copy-Item (Join-Path $bin "llvm-ar.exe") (Join-Path $dt "dlltool.exe") -Force
$env:PATH = "$dt;$bin;$env:PATH"
$env:RUSTFLAGS = "-Clinker=rust-lld"
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "Temp\$TargetName"
