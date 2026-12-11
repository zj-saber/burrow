# Builds Burrow's setup, dist\Burrow-<version>-setup.exe, next to the release zip the in-app
# updater downloads (dist\Burrow-<version>-windows-x64.zip, Burrow\Burrow.exe inside). Both carry
# the same Burrow.exe; the updater only ever looks for the zip, so releases keep both.
#
#   .\installer\build_setup.ps1                 builds a stable Burrow (app\build.ps1 stable), then both files
#   .\installer\build_setup.ps1 -Zip <zip>      the setup for a release zip that already exists (no build)
#
# Needs Inno Setup 6:  winget install --id JRSoftware.InnoSetup -e --scope user
param([string]$Zip)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force $dist | Out-Null

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 isn't installed: winget install --id JRSoftware.InnoSetup -e --scope user" }

$stage = Join-Path $env:TEMP "burrow-setup-$PID"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force (Join-Path $stage "Burrow") | Out-Null
try {
    if ($Zip) {
        $Zip = (Resolve-Path $Zip).Path
        if ((Split-Path $Zip -Leaf) -notmatch '^Burrow-(.+)-windows-x64\.zip$') { throw "Not a Burrow release zip: $Zip" }
        $version = $Matches[1]
        & "$env:SystemRoot\System32\tar.exe" -xf $Zip -C $stage
        if ($LASTEXITCODE) { throw "Couldn't unpack $Zip" }
    } else {
        $version = (Select-String -Path (Join-Path $root "app\Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
        & (Join-Path $root "app\build.ps1") stable
        if ($LASTEXITCODE) { throw "The build failed" }
        Copy-Item (Join-Path $env:LOCALAPPDATA "Temp\bapp\release\Burrow.exe") (Join-Path $stage "Burrow\Burrow.exe")
        $Zip = Join-Path $dist "Burrow-$version-windows-x64.zip"
        Remove-Item $Zip -ErrorAction SilentlyContinue
        # tar's zip (Windows' own), as the updater unpacks it with the same tar
        & "$env:SystemRoot\System32\tar.exe" -a -cf $Zip -C $stage Burrow
        if ($LASTEXITCODE) { throw "Couldn't make $Zip" }
    }
    $exe = Join-Path $stage "Burrow\Burrow.exe"
    if (-not (Test-Path $exe)) { throw "There's no Burrow\Burrow.exe in $Zip" }

    & $iscc /Q "/DAppVersion=$version" "/DSourceExe=$exe" "/O$dist" (Join-Path $PSScriptRoot "burrow.iss")
    if ($LASTEXITCODE) { throw "Inno Setup failed ($LASTEXITCODE)" }
} finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
}
Write-Host "Setup: $(Join-Path $dist "Burrow-$version-setup.exe")"
Write-Host "Zip:   $Zip"
