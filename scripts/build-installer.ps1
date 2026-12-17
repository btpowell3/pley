# Windows installer from a release folder (Inno Setup 6.7 or newer):
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -Release dist\pley-server-<version>-windows-<arch>
#     [-OutDir dist] [-Ffmpeg <an FFmpeg build's bin folder>] [-Flavor <name>]
# Output: pley-server-<version>[-<flavor>]-windows-<arch>-setup.exe in -OutDir (default: dist).
# scripts\build.ps1 -Installer runs it. What the installer does is in
# deploy\windows\README.md.
param(
    [Parameter(Mandatory)][string]$Release,
    [string]$OutDir,
    # The FFmpeg the installer carries and pley runs: an FFmpeg build's bin
    # folder (ffmpeg.exe, ffprobe.exe and its DLLs). Default: the release
    # folder's own, in ffmpeg\bin, else the one on PATH.
    [string]$Ffmpeg,
    # A name for the build in the file name, such as fel.
    [string]$Flavor
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$Release = (Resolve-Path $Release).Path
$name = Split-Path $Release -Leaf
if ($name -notmatch '^pley-server-(.+)-windows-(x86_64|arm64)$') {
    throw "$name isn't a Windows release folder (pley-server-<version>-windows-<x86_64|arm64>)"
}
$version, $archName = $Matches[1], $Matches[2]
$arch = if ($archName -eq "arm64") { "arm64" } else { "x64" }
if (-not $OutDir) { $OutDir = Join-Path $root "dist" }
New-Item -ItemType Directory -Force $OutDir | Out-Null

$iscc = @(
    $env:ISCC,
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6.7 or newer isn't installed (winget install JRSoftware.InnoSetup), or set ISCC to its ISCC.exe" }

if (-not $Ffmpeg -and (Test-Path (Join-Path $Release "ffmpeg\bin\ffmpeg.exe"))) {
    # The release folder's own, which build.ps1 -Ffmpeg put there.
    $Ffmpeg = Join-Path $Release "ffmpeg\bin"
}
if (-not $Ffmpeg) {
    # The FFmpeg on PATH, in the folder its link leads to (WinGet's are links).
    $found = Get-Command ffmpeg.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $found) { throw "no FFmpeg for the installer: pass -Ffmpeg <an FFmpeg build's bin folder>, or put one on PATH" }
    $item = Get-Item $found.Source
    $exe = if ($item.LinkType) { @($item.Target)[0] } else { $item.FullName }
    if (-not [IO.Path]::IsPathRooted($exe)) { $exe = Join-Path $item.DirectoryName $exe }
    $Ffmpeg = Split-Path $exe -Parent
}
$Ffmpeg = (Resolve-Path $Ffmpeg).Path
foreach ($exe in "ffmpeg.exe", "ffprobe.exe") {
    if (-not (Test-Path (Join-Path $Ffmpeg $exe))) { throw "$Ffmpeg has no $exe" }
}
# "ffmpeg version n9.0.2-pley-dovi-el Copyright…" names it.
$label = "FFmpeg"
try {
    $first = & (Join-Path $Ffmpeg "ffmpeg.exe") -hide_banner -version | Select-Object -First 1
    if ($first -match '^ffmpeg version (\S+)') { $label = "FFmpeg $($Matches[1])" }
} catch {}
Write-Host "carrying $label from $Ffmpeg"

$defines = @(
    "/DAppVersion=$version", "/DSourceDir=$Release", "/DArch=$arch", "/DOutputDir=$((Resolve-Path $OutDir).Path)",
    "/DFfmpegDir=$Ffmpeg", "/DFfmpegLabel=$label"
)
if ($Flavor) { $defines += "/DFlavor=$Flavor" }
& $iscc /Q @defines (Join-Path $root "deploy\windows\pley.iss")
if ($LASTEXITCODE) { throw "the installer didn't build" }
$flavored = if ($Flavor) { "-$Flavor" } else { "" }
Write-Host "wrote $(Join-Path $OutDir "pley-server-$version$flavored-windows-$archName-setup.exe")" -ForegroundColor Green
