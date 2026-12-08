# Builds the interface prototypes into %LOCALAPPDATA%\Temp\bpt\release (a short path: this
# repo's folder is too deep for some build tools).
#
# Two fixes for the GNU toolchain without a full MinGW install, both from Rust's own tools:
# - newer Windows crates link with "raw-dylib", which needs dlltool; the bundled GNU one needs
#   an assembler that isn't shipped, so LLVM's (llvm-ar run under the name dlltool, from the
#   llvm-tools component) is used instead;
# - GNU ld mixes those import libraries badly with MinGW's (some imports are never filled in,
#   and the app crashes at its first call), so rust-lld does the linking.
$ErrorActionPreference = "Stop"
$tc = & rustup run stable rustc --print sysroot
$bin = Join-Path $tc "lib\rustlib\x86_64-pc-windows-gnu\bin"
if (-not (Test-Path (Join-Path $bin "llvm-ar.exe"))) { rustup component add llvm-tools }
$dt = Join-Path $env:LOCALAPPDATA "Temp\bdt"
New-Item -ItemType Directory -Force $dt | Out-Null
Copy-Item (Join-Path $bin "llvm-ar.exe") (Join-Path $dt "dlltool.exe") -Force
$env:PATH = "$dt;$bin;$env:PATH"
$env:RUSTFLAGS = "-Clinker=rust-lld"
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA "Temp\bpt"
Push-Location $PSScriptRoot
try { cargo build --release } finally { Pop-Location }
Copy-Item (Join-Path $PSScriptRoot "win32\burrow-win32.exe.manifest") (Join-Path $env:CARGO_TARGET_DIR "release") -Force
