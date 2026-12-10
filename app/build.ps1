# Builds the Rust app into %LOCALAPPDATA%\Temp\bapp\release\Burrow.exe (see tools\rust_env.ps1).
# .\app\build.ps1 test  runs its unit tests instead; .\app\build.ps1 stable  builds a stable release
# (its version from Cargo.toml, the stable icon, and updates from stable releases only);
# .\app\build.ps1 lite  builds Burrow Lite (a nightly: the GPU renderer, the slow extras left out).
param([string]$What = "build")
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\tools\rust_env.ps1") $(if ($What -eq "lite") { "bapp-lite" } else { "bapp" })   # Lite builds apart
Push-Location $PSScriptRoot
try {
    if ($What -eq "stable") { $env:BURROW_CHANNEL = "stable" } else { Remove-Item Env:BURROW_CHANNEL -ErrorAction SilentlyContinue }
    if ($What -eq "test") { cargo test --release }
    elseif ($What -eq "lite") { cargo build --release --features lite }
    else { cargo build --release }
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally { Pop-Location }
