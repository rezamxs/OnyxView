# Register OnyxView for "Open With" on Windows (per-user, HKCU).
# PowerShell 5.1 compatible — no null-coalescing operator, no PS7-only syntax.
# Usage (run from the OnyxView folder, or pass -ExePath):
#   powershell -ExecutionPolicy Bypass -File scripts\register_open_with.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\register_open_with.ps1 -Unregister
# Works both from a source checkout and from the extracted release zip.
param(
    [string]$ExePath = "",
    [switch]$Unregister
)

$ErrorActionPreference = "Stop"

if (-not $ExePath) {
    # Source checkout: dist\OnyxView\OnyxView.exe. Release zip: the script
    # sits in OnyxView\scripts\, next to ..\OnyxView.exe.
    $ExePath = Join-Path $PSScriptRoot "..\dist\OnyxView\OnyxView.exe"
    $releaseExe = Join-Path $PSScriptRoot "..\OnyxView.exe"
    if (-not (Test-Path $ExePath) -and (Test-Path $releaseExe)) {
        $ExePath = $releaseExe
    }
}
$ExePath = [System.IO.Path]::GetFullPath($ExePath)

$ProgId = "OnyxView.Media"
$Extensions = @(
    ".mp4", ".mkv", ".avi", ".mov", ".webm", ".wmv", ".flv", ".m4v",
    ".mpg", ".mpeg", ".ts", ".m2ts", ".3gp", ".ogv", ".rm", ".rmvb",
    ".mp3", ".wav", ".flac", ".aac", ".m4a", ".ogg", ".oga", ".opus",
    ".wma", ".amr", ".aiff",
    ".jpg", ".jpeg", ".jfif", ".jpe", ".png", ".bmp", ".tiff", ".tif", ".ico", ".svg",
    ".webp", ".avif", ".heic", ".heif", ".gif", ".apng"
)

function Remove-ProgIdValues {
    # Unregister must remove the ProgID from EVERY extension key, not just
    # delete the ProgID key itself (the old GlassViewer script missed this).
    foreach ($ext in $Extensions) {
        $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\OpenWithProgids"
        if (Test-Path $key) {
            Remove-ItemProperty -Path $key -Name $ProgId -ErrorAction SilentlyContinue
        }
    }
}

if ($Unregister) {
    Remove-ProgIdValues
    $progKey = "HKCU:\Software\Classes\$ProgId"
    if (Test-Path $progKey) { Remove-Item -Path $progKey -Recurse -Force }
    Write-Host "OnyxView unregistered from Open With."
    exit 0
}

if (-not (Test-Path $ExePath)) {
    Write-Error "OnyxView.exe not found at: $ExePath (build it first, see docs/BUILD.md)"
    exit 1
}

# ProgID: what Windows runs when the user picks OnyxView.
$progKey = "HKCU:\Software\Classes\$ProgId"
New-Item -Path $progKey -Force | Out-Null
Set-ItemProperty -Path $progKey -Name "(default)" -Value "OnyxView media file"
New-Item -Path "$progKey\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path "$progKey\shell\open\command" -Name "(default)" -Value "`"$ExePath`" `"%1`""

foreach ($ext in $Extensions) {
    $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\OpenWithProgids"
    if (-not (Test-Path $key)) { New-Item -Path $key -Force | Out-Null }
    # A ProgID value is a REG_NONE entry; an empty byte array is the usual form.
    $existing = Get-ItemProperty -Path $key -Name $ProgId -ErrorAction SilentlyContinue
    if ($null -eq $existing) {
        New-ItemProperty -Path $key -Name $ProgId -PropertyType None -Value ([byte[]]@()) -Force | Out-Null
    }
}

Write-Host "OnyxView registered for Open With on $($Extensions.Count) extensions."
Write-Host "In Explorer: select files, right-click, Open With > OnyxView."
