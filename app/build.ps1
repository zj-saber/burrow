# Builds the Rust app into %LOCALAPPDATA%\Temp\bapp\release\Burrow.exe (see tools\rust_env.ps1).
# .\app\build.ps1 test  runs its unit tests instead.
param([string]$What = "build")
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\tools\rust_env.ps1") bapp
Push-Location $PSScriptRoot
try {
    if ($What -eq "test") { cargo test --release } else { cargo build --release }
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally { Pop-Location }
