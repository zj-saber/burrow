# Builds the interface prototypes into %LOCALAPPDATA%\Temp\bpt\release (see tools\rust_env.ps1).
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\tools\rust_env.ps1") bpt
Push-Location $PSScriptRoot
try { cargo build --release } finally { Pop-Location }
Copy-Item (Join-Path $PSScriptRoot "win32\burrow-win32.exe.manifest") (Join-Path $env:CARGO_TARGET_DIR "release") -Force
