# SPDX-License-Identifier: MPL-2.0
# Builds the Hive Windows per-user NSIS installer using port/tools/windows/hive.nsi.
# Usage:
#   .\port\tools\windows\build-nsis.ps1 [-SourceDir <dir>] [-OutputDir <dir>] [-Arch x64|arm64]
param(
    [string]$SourceDir = "",
    [string]$OutputDir = "",
    [ValidateSet("x64", "arm64")]
    [string]$Arch = "x64"
)

$ErrorActionPreference = "Stop"

$RepoDir = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$ProductPath = Join-Path $RepoDir "port\product.json"
$Product = Get-Content $ProductPath -Raw | ConvertFrom-Json

$NameLong = $Product.nameLong
$NameShort = $Product.nameShort
$ApplicationName = $Product.applicationName
$BaseVersion = ($Product.version -split "-")[0]
$Version = "$BaseVersion.$($Product.release)"
$RawVersion = $Version

$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoDir "native\target" }
if (-not $SourceDir) {
    $SourceDir = Join-Path $TargetDir "$NameShort-win32-$Arch"
}
if (-not $OutputDir) {
    $OutputDir = $TargetDir
}

if (-not (Test-Path $SourceDir)) {
    throw "SourceDir not found: $SourceDir. Run package-windows first (or pass -SourceDir)."
}
# The host bundle and its node_modules come from package-windows (port/tools/package/app-files.ts); a folder staged by
# hand installs an app whose extension host never starts.
foreach ($required in @("resources\app\out-exthost\bootstrap-exthost.js", "resources\app\node_modules", "resources\app\product.json")) {
    if (-not (Test-Path (Join-Path $SourceDir $required))) {
        throw "SourceDir is missing $required. Package it with port/tools/windows/package-windows."
    }
}

$MakensisCmd = Get-Command makensis -ErrorAction SilentlyContinue
if ($MakensisCmd) {
    $MakensisPath = $MakensisCmd.Source
} else {
    $Candidates = @(
        "${env:ProgramFiles(x86)}\NSIS\makensis.exe",
        "${env:ProgramFiles}\NSIS\makensis.exe",
        "$env:LOCALAPPDATA\Programs\NSIS\makensis.exe",
        "$env:USERPROFILE\scoop\apps\nsis\current\makensis.exe"
    )
    $MakensisPath = $Candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $MakensisPath) {
    throw "makensis not found on PATH or standard install locations. Install NSIS with: winget install NSIS.NSIS"
}

$NsiScript = Join-Path $PSScriptRoot "hive.nsi"
& $MakensisPath /V3 `
    "/DSourceDir=$SourceDir" `
    "/DOutputDir=$OutputDir" `
    "/DArch=$Arch" `
    "/DVersion=$Version" `
    "/DRawVersion=$RawVersion" `
    "/DNameLong=$NameLong" `
    "/DNameShort=$NameShort" `
    "/DApplicationName=$ApplicationName" `
    "/DRepoDir=$RepoDir" `
    $NsiScript

if ($LASTEXITCODE -ne 0) {
    throw "makensis failed with exit code $LASTEXITCODE"
}

$InstallerPath = Join-Path $OutputDir "${NameShort}UserSetup-${Arch}-${Version}.exe"
Write-Host "Built NSIS installer: $InstallerPath"
