# Builds the Windows packages into target\package:
#   S4RS-Setup-<version>.exe                  installer (Inno Setup 6.3+; arm64: ...-arm64.exe)
#   S4RS-Windows-<arch>-<version>.zip         portable game: launcher + game
#   S4RS-Asset-Studio-Windows-<arch>-<version>.zip   the Asset Studio
# The exes use a static C runtime, so no VC++ redistributable is needed.
# Usage (from anywhere): powershell -ExecutionPolicy Bypass -File tools\package\windows.ps1 [-Arch x64|arm64]
# Without -Arch it builds for the machine's own architecture (rustc's host).
param([ValidateSet('x64', 'arm64')][string]$Arch)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$pkg = Join-Path $root 'target\package'
$buildDir = Join-Path $root 'target\package-build'

$toml = Get-Content (Join-Path $root 'crates\s4-game\Cargo.toml') -Raw
if ($toml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'no version in crates\s4-game\Cargo.toml' }
$version = $Matches[1]
if (-not $Arch) {
    $Arch = if ((rustc -vV | Out-String) -match 'host: aarch64') { 'arm64' } else { 'x64' }
}
$target = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }[$Arch]
Write-Host "S4RS $version ($target)"

$env:RUSTFLAGS = '-C target-feature=+crt-static'
$env:CARGO_TARGET_DIR = $buildDir
try {
    Push-Location $root
    cargo build --release --locked --target $target -p s4-game -p s4-portable --features s4-game/package
    if ($LASTEXITCODE -ne 0) { throw "cargo build of the game failed ($LASTEXITCODE)" }
    Pop-Location
    Push-Location (Join-Path $root 'studio')
    cargo build --release --locked --target $target
    if ($LASTEXITCODE -ne 0) { throw "cargo build of the Asset Studio failed ($LASTEXITCODE)" }
    Pop-Location
} finally {
    Remove-Item Env:RUSTFLAGS, Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
}
$game = Join-Path $buildDir "$target\release\s4-game.exe"
$launcher = Join-Path $buildDir "$target\release\s4-portable.exe"
$studio = Join-Path $buildDir "$target\release\s4-asset-studio.exe"

New-Item -ItemType Directory -Force $pkg | Out-Null

function New-Zip([string]$top, [hashtable]$files, [string]$zipName) {
    $stage = Join-Path $pkg 'stage'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    $dir = Join-Path $stage $top
    New-Item -ItemType Directory -Force $dir | Out-Null
    foreach ($name in $files.Keys) { Copy-Item $files[$name] (Join-Path $dir $name) }
    $zip = Join-Path $pkg $zipName
    if (Test-Path $zip) { Remove-Item -Force $zip }
    Compress-Archive -Path $dir -DestinationPath $zip -CompressionLevel Optimal
    Remove-Item -Recurse -Force $stage
    Write-Host ('{0}: {1:N1} MB' -f $zip, ((Get-Item $zip).Length / 1MB))
}

New-Zip 'S4RS' @{
    'S4RS.exe'        = $launcher
    's4-game.exe'     = $game
    'S4RS-README.txt' = (Join-Path $PSScriptRoot 'README-windows-portable.txt')
} "S4RS-Windows-$Arch-$version.zip"

New-Zip 'S4RS-Asset-Studio' @{
    's4-asset-studio.exe' = $studio
    'README.txt'          = (Join-Path $PSScriptRoot 'README-asset-studio.txt')
} "S4RS-Asset-Studio-Windows-$Arch-$version.zip"

$iscc = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found (winget install -e --id JRSoftware.InnoSetup --scope user)' }
& $iscc "/DAppVersion=$version" "/DExe=$game" "/DOutDir=$pkg" "/DArch=$Arch" (Join-Path $PSScriptRoot 's4rs.iss')
if ($LASTEXITCODE -ne 0) { throw "ISCC failed ($LASTEXITCODE)" }
$suffix = if ($Arch -eq 'arm64') { '-arm64' } else { '' }
$out = Join-Path $pkg "S4RS-Setup-$version$suffix.exe"
Write-Host ('{0}: {1:N1} MB' -f $out, ((Get-Item $out).Length / 1MB))
