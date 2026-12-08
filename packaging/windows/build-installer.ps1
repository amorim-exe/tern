# Builds myterm in release mode and packages dist\myterm-<version>-windows-x64-setup.exe
# plus a portable zip.
#   .\packaging\windows\build-installer.ps1 [-TargetDir target] [-Iscc path\to\ISCC.exe] [-NoBuild]
param(
    [string]$TargetDir = "target",
    [string]$Iscc = "",
    [switch]$NoBuild
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path "$PSScriptRoot\..\.."
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $NoBuild) {
    cargo build --release --target-dir $TargetDir
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}
$bin = Resolve-Path (Join-Path $TargetDir "release")

if (-not $Iscc) {
    $candidates = @(
        (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source,
        "D:\dev\InnoSetup\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) }
    if (-not $candidates) { throw "Inno Setup 6 not found: winget install JRSoftware.InnoSetup" }
    $Iscc = @($candidates)[0]
}

New-Item -ItemType Directory -Force dist | Out-Null
& $Iscc /Q "/DAppVersion=$version" "/DBinDir=$bin" packaging\windows\myterm.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

# Portable zip: just the exe and docs.
$zip = "dist\myterm-$version-windows-x64-portable.zip"
$stage = Join-Path $env:TEMP "myterm-portable-$version"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item "$bin\myterm.exe", README.md, config.default.toml, assets\fonts\DejaVu-LICENSE.txt $stage
Compress-Archive -Path "$stage\*" -DestinationPath $zip -Force
Remove-Item -Recurse -Force $stage

Get-ChildItem dist | Where-Object Name -like "myterm-$version-windows*" | Format-Table Name, Length
