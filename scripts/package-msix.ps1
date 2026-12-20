<#
.SYNOPSIS
  Builds NerveDeck and packs an unsigned MSIX + .msixupload for Partner Center.
  The Store signs on ingestion.

.PARAMETER Register
  Register the layout folder as a packaged app for local testing (needs Developer Mode).
#>
param(
  [string]$IdentityName = $env:MSIX_IDENTITY_NAME,
  [string]$Publisher = $env:MSIX_PUBLISHER,
  [string]$PublisherDisplayName = $env:MSIX_PUBLISHER_DISPLAY_NAME,
  [switch]$Register,
  [switch]$SkipBuild,
  [string]$ExePath
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tauri = Join-Path $root 'app\src-tauri'

# Partner Center product identity (public values, not secrets): the MSIX_* env vars, which the
# release workflow sets from repository variables. Without them the package gets a throwaway
# identity that only works for a local test build.
if (-not $IdentityName) { $IdentityName = 'NerveDeck.Dev' }
if (-not $Publisher) { $Publisher = 'CN=NerveDeck.Dev' }
if (-not $PublisherDisplayName) { $PublisherDisplayName = 'NerveDeck contributors' }
$placeholderIdentity = ($IdentityName -eq 'NerveDeck.Dev') # only when overridden for a throwaway local build

# One version: tauri.conf.json is the source; the others must match.
function Get-TomlVersion([string]$path) {
  (Select-String -Path $path -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
}
$version = (Get-Content (Join-Path $tauri 'tauri.conf.json') -Raw | ConvertFrom-Json).version
$others = [ordered]@{
  'app/package.json'          = (Get-Content (Join-Path $root 'app\package.json') -Raw | ConvertFrom-Json).version
  'app/src-tauri/Cargo.toml'  = Get-TomlVersion (Join-Path $tauri 'Cargo.toml')
  'Cargo.toml (workspace)'    = Get-TomlVersion (Join-Path $root 'Cargo.toml')
}
foreach ($k in $others.Keys) {
  if ($others[$k] -ne $version) { throw "Version mismatch: $k is $($others[$k]) but tauri.conf.json is $version" }
}
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Version '$version' must be X.Y.Z (MSIX cannot express pre-release tags)" }
$msixVersion = "$version.0"

if (-not $SkipBuild) {
  Push-Location (Join-Path $root 'app')
  try {
    npm run tauri build -- --no-bundle
    if ($LASTEXITCODE) { throw 'tauri build failed' }
  } finally { Pop-Location }
}
if (-not $ExePath) { $ExePath = Join-Path $root 'target\release\nervedeck-app.exe' }
if (-not (Test-Path $ExePath)) { throw "Missing $ExePath" }

$out = Join-Path $root 'dist-msix'
$layout = Join-Path $out 'layout'
# A previous -Register points at dist-msix\layout; deleting that folder under a registered
# (or running) package makes the next register fail with 0x80070003. Unregister first.
if ($Register) { Get-AppxPackage $IdentityName | Remove-AppxPackage -ErrorAction SilentlyContinue }
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Path (Join-Path $layout 'Assets') | Out-Null
Copy-Item $ExePath (Join-Path $layout 'NerveDeck.exe')

# Tile, taskbar and Store images with their scale-* / targetsize-* variants, made by
# ../creative/src/store.mjs (node store.mjs --only=msix --deploy).
Copy-Item (Join-Path $tauri 'windows\msix\Assets\*.png') (Join-Path $layout 'Assets')

$manifest = Get-Content (Join-Path $tauri 'windows\msix\AppxManifest.xml.in') -Raw
$manifest = $manifest.Replace('@IDENTITY_NAME@', $IdentityName).Replace('@PUBLISHER@', $Publisher).Replace('@PUBLISHER_DISPLAY_NAME@', $PublisherDisplayName).Replace('@VERSION@', $msixVersion)
Set-Content (Join-Path $layout 'AppxManifest.xml') $manifest -Encoding UTF8

# resources.pri indexes the qualified images; without it Windows only sees the unqualified files.
$sdkBin = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64" -Directory -ErrorAction SilentlyContinue |
  Where-Object { Test-Path (Join-Path $_.FullName 'makepri.exe') } | Sort-Object FullName | Select-Object -Last 1
if (-not $sdkBin) { throw 'makepri.exe not found; install the Windows 10/11 SDK' }
$makepri = Join-Path $sdkBin.FullName 'makepri.exe'
$priConfig = Join-Path $out 'priconfig.xml'
& $makepri createconfig /cf $priConfig /dq en-US /pv 10.0.0 /o | Out-Null
if ($LASTEXITCODE) { throw 'makepri createconfig failed' }
# One resources.pri: the default config splits per scale, which only suits a bundle.
(Get-Content $priConfig -Raw) -replace '(?s)<packaging>.*?</packaging>', '' | Set-Content $priConfig -Encoding UTF8
& $makepri new /pr $layout /cf $priConfig /mn (Join-Path $layout 'AppxManifest.xml') /of (Join-Path $layout 'resources.pri') /o | Out-Null
if ($LASTEXITCODE) { throw 'makepri new failed' }

if ($Register) {
  Add-AppxPackage -Register (Join-Path $layout 'AppxManifest.xml')
  Write-Host "Registered. Remove with: Get-AppxPackage $IdentityName | Remove-AppxPackage"
  return
}

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
  Sort-Object FullName | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe not found; install the Windows 10/11 SDK' }
$msix = Join-Path $out "NerveDeck_${msixVersion}_x64.msix"
& $makeappx.FullName pack /d $layout /p $msix /o
if ($LASTEXITCODE) { throw 'makeappx failed' }

# Partner Center takes a zip of the package with the .msixupload extension.
$upload = [IO.Path]::ChangeExtension($msix, 'msixupload')
$zip = "$upload.zip"
Compress-Archive -Path $msix -DestinationPath $zip -Force
Move-Item $zip $upload -Force
Write-Host "Built $msix and $upload"
if ($placeholderIdentity) { Write-Warning 'Placeholder identity: fill in the Partner Center values before submitting.' }
