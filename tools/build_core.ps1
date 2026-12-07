# Builds the Rust core (core\) into burrow\native\burrow_core.dll.
# Optional: without Rust (https://rustup.rs) Burrow runs on its Python code alone.
# Returns $true if the DLL was built.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) {
    $c = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
    if (Test-Path $c) { $cargo = $c }
}
if (-not $cargo) {
    Write-Host "Rust not found: building without the Rust core (Burrow uses its Python code)."
    return $false
}
Push-Location (Join-Path $root "core")
try {
    $ErrorActionPreference = "Continue"           # cargo writes progress to stderr
    & $cargo build --release --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}
$out = Join-Path $root "burrow\native"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item (Join-Path $root "core\target\release\burrow_core.dll") $out -Force
Write-Host "Rust core: $out\burrow_core.dll"
return $true
