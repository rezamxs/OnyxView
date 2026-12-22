# Assemble the OnyxView app folder (Rust exe + checksum-pinned libVLC +
# LGPL/BSD libheif/libde265/dav1d DLLs), and optionally build the Inno Setup
# installer (`OnyxView-<ver>-Setup.exe` + `.sha256`).
#   pwsh rust/scripts/package.ps1 -Exe rust/target/release/onyxview.exe -Out dist/OnyxView [-HeifDir build/heif] [-BuildInstaller] [-InstallerOut dist]
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Out,
    [string]$HeifDir = "",
    [switch]$BuildInstaller,
    [string]$InstallerOut = "dist"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)   # repo root

function Read-EnvMap([string]$Path) {
    $map = @{}
    Get-Content $Path | Where-Object { $_ -match '^\w+=' } |
        ForEach-Object { $k, $v = $_ -split '=', 2; $map[$k] = $v }
    return $map
}

function Assert-SafeOutputDir([string]$Dir, [string]$RepoRoot) {
    if ([string]::IsNullOrWhiteSpace($Dir)) { throw "refusing to remove empty -Out path" }
    $full = [IO.Path]::GetFullPath($Dir).TrimEnd('\', '/')
    $rootFull = [IO.Path]::GetFullPath($RepoRoot).TrimEnd('\', '/')
    $driveRoot = [IO.Path]::GetPathRoot($full).TrimEnd('\', '/')
    $profile = [IO.Path]::GetFullPath($env:USERPROFILE).TrimEnd('\', '/')
    if ($full -eq $driveRoot -or $full -eq $rootFull -or $full -eq $profile) {
        throw "refusing to delete unsafe -Out path: $full"
    }
    $depth = ($full -split '[\\/]').Count
    if ($depth -lt 3) {
        throw "refusing to delete shallow -Out path: $full"
    }
}

$cfg = Read-EnvMap (Join-Path $PSScriptRoot "libvlc.env")
$heifCfg = Read-EnvMap (Join-Path $PSScriptRoot "libheif.env")

# 1) libVLC, verified against VideoLAN's published sha256
$cache = Join-Path ([IO.Path]::GetTempPath()) "onyxview-vlc-$($cfg.VLC_VERSION)"
$archive = "$cache.7z"
if (-not (Test-Path $archive)) { Invoke-WebRequest -Uri $cfg.VLC_URL -OutFile $archive }
$hash = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
if ($hash -ne $cfg.VLC_SHA256) { Remove-Item $archive -Force; throw "libVLC checksum mismatch: $hash" }
if (-not (Test-Path (Join-Path $cache "vlc-$($cfg.VLC_VERSION)\libvlc.dll"))) {
    $tmpExtract = "$cache.extract-$PID"
    if (Test-Path $tmpExtract) { Remove-Item -Recurse -Force $tmpExtract }
    7z x -y "-o$tmpExtract" $archive | Out-Null
    if ($LASTEXITCODE -ne 0) {
        Remove-Item -Recurse -Force $tmpExtract -ErrorAction SilentlyContinue
        throw "7z failed to extract libVLC (exit code $LASTEXITCODE)"
    }
    if (Test-Path $cache) { Remove-Item -Recurse -Force $cache }
    Move-Item $tmpExtract $cache
}
$vlc = Join-Path $cache "vlc-$($cfg.VLC_VERSION)"

# 2) App folder (validated before recursive delete)
Assert-SafeOutputDir -Dir $Out -RepoRoot $root
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item $Exe (Join-Path $Out "OnyxView.exe")
Copy-Item (Join-Path $vlc "libvlc.dll"), (Join-Path $vlc "libvlccore.dll") $Out

# Whole plugin folders a local media player needs, minus encoders, network
# streaming and chiptune/MIDI synths. Display outputs are picked singly below.
$dirs = "audio_filter", "audio_mixer", "audio_output", "codec", "demux", "packetizer", "stream_filter", "video_chroma"
$drop = "libx264_plugin.dll", "libx26410b_plugin.dll", "libx265_plugin.dll", "libqsv_plugin.dll", "libaom_plugin.dll",
        "libzvbi_plugin.dll", "libfluidsynth_plugin.dll", "libschroedinger_plugin.dll", "libadaptive_plugin.dll",
        "libsid_plugin.dll", "libgme_plugin.dll", "libmod_plugin.dll", "libdemux_chromecast_plugin.dll", "libplaylist_plugin.dll"
foreach ($d in $dirs) {
    $dst = Join-Path $Out "plugins\$d"
    New-Item -ItemType Directory -Force $dst | Out-Null
    Get-ChildItem (Join-Path $vlc "plugins\$d") -Filter *.dll | Where-Object { $drop -notcontains $_.Name } |
        Copy-Item -Destination $dst
}
# single plugins from the other folders
$single = "access\libfilesystem_plugin.dll", "video_output\libvmem_plugin.dll", "video_filter\libdeinterlace_plugin.dll",
          "video_output\libdirect3d11_plugin.dll", "video_output\libdirect3d9_plugin.dll",
          "video_output\libwingdi_plugin.dll", "video_output\libdrawable_plugin.dll",
          "video_filter\libtransform_plugin.dll", "video_filter\libblend_plugin.dll", "text_renderer\libfreetype_plugin.dll",
          "misc\libxml_plugin.dll",
          "d3d9\libdirect3d9_filters_plugin.dll", "d3d11\libdirect3d11_filters_plugin.dll"
foreach ($p in $single) {
    $dst = Join-Path $Out "plugins\$(Split-Path -Parent $p)"
    New-Item -ItemType Directory -Force $dst | Out-Null
    Copy-Item (Join-Path $vlc "plugins\$p") $dst
}
$required = "codec\libsubsdec_plugin.dll", "codec\liblibass_plugin.dll", "codec\libwebvtt_plugin.dll",
            "text_renderer\libfreetype_plugin.dll", "demux\libsubtitle_plugin.dll", "demux\libmkv_plugin.dll",
            "demux\libts_plugin.dll", "demux\libasf_plugin.dll", "demux\libreal_plugin.dll",
            "codec\libavcodec_plugin.dll", "codec\libd3d11va_plugin.dll", "codec\libdxva2_plugin.dll",
            "d3d9\libdirect3d9_filters_plugin.dll", "d3d11\libdirect3d11_filters_plugin.dll",
            "video_chroma\libswscale_plugin.dll", "video_filter\libblend_plugin.dll", "video_output\libvmem_plugin.dll",
            "video_output\libdirect3d11_plugin.dll", "video_output\libdirect3d9_plugin.dll", "video_output\libdrawable_plugin.dll"
$missing = $required | Where-Object { -not (Test-Path (Join-Path $Out "plugins\$_")) }
if ($missing) { throw "required libVLC plugins missing: $($missing -join ', ')" }

# plugin cache: libVLC starts without scanning every DLL
& (Join-Path $vlc "vlc-cache-gen.exe") (Join-Path $Out "plugins")
if ($LASTEXITCODE -ne 0) { throw "vlc-cache-gen failed ($LASTEXITCODE)" }

# 3) LGPL/BSD HEIC+AVIF runtime DLLs (built from sha256-pinned official sources)
$heifNotice = "libheif / libde265 / dav1d  not bundled in this build (HEIC/AVIF disabled at runtime)."
if ($HeifDir) {
    if (-not (Test-Path $HeifDir)) { throw "HeifDir not found: $HeifDir" }
    $x265 = Get-ChildItem $HeifDir -Filter "*x265*"
    if ($x265) { throw "refusing to bundle GPL x265 DLL: $($x265.Name -join ', ')" }
    Get-ChildItem $HeifDir -Filter "*.dll" | Copy-Item -Destination $Out -Force
    foreach ($lic in "libheif-COPYING.txt", "libde265-COPYING.txt", "dav1d-COPYING.txt") {
        $lp = Join-Path $HeifDir $lic
        if (Test-Path $lp) { Copy-Item $lp $Out -Force }
    }
    $heifShaFile = Join-Path $HeifDir "heif-sha256.txt"
    $heifDllHashes = if (Test-Path $heifShaFile) { (Get-Content $heifShaFile) -join "`n    " } else { "(no manifest)" }
    # Verify copied DLL hashes match the build manifest
    if (Test-Path $heifShaFile) {
        foreach ($line in (Get-Content $heifShaFile)) {
            if ($line -match '^([0-9a-f]{64})\s+(.+)$') {
                $expected, $dllName = $Matches[1], $Matches[2]
                $target = Join-Path $Out $dllName
                if (-not (Test-Path $target)) { throw "missing HEIF DLL: $dllName" }
                $actual = (Get-FileHash $target -Algorithm SHA256).Hash.ToLower()
                if ($actual -ne $expected) { throw "HEIF DLL sha256 mismatch for ${dllName}: $actual != $expected" }
            }
        }
    }
    $heifNotice = @"
heif.dll (libheif $($heifCfg.LIBHEIF_VERSION)), libde265.dll (libde265 $($heifCfg.LIBDE265_VERSION)), dav1d.dll (dav1d $($heifCfg.DAV1D_VERSION))
    Built without x265/GPL encoders from sha256-verified official sources:
    - libheif (LGPL-3.0+): $($heifCfg.LIBHEIF_URL) (sha256 $($heifCfg.LIBHEIF_SHA256)), see libheif-COPYING.txt
    - libde265 (LGPL-3.0+): $($heifCfg.LIBDE265_URL) (sha256 $($heifCfg.LIBDE265_SHA256)), see libde265-COPYING.txt
    - dav1d (BSD-2-Clause): $($heifCfg.DAV1D_URL) (sha256 $($heifCfg.DAV1D_SHA256)), see dav1d-COPYING.txt
    DLL sha256:
    $heifDllHashes
"@
}

# 4) Licences
Copy-Item (Join-Path $root "LICENSE") $Out
Copy-Item (Join-Path $vlc "COPYING.txt") (Join-Path $Out "libvlc-COPYING.txt")
Copy-Item (Join-Path $root "rust\assets\Vazirmatn-OFL.txt") $Out
$version = (Get-Item $Exe).VersionInfo.ProductVersion
@"
OnyxView $version - third-party software in this folder

libvlc.dll, libvlccore.dll, plugins\  VLC media player $($cfg.VLC_VERSION) by VideoLAN, unmodified
    binaries from $($cfg.VLC_URL)
    (sha256 $($cfg.VLC_SHA256)). LGPL-2.1+ / GPL-2.0+, see libvlc-COPYING.txt.
    Source: https://download.videolan.org/pub/videolan/vlc/$($cfg.VLC_VERSION)/
$heifNotice
Vazirmatn font (embedded in OnyxView.exe)  SIL Open Font License 1.1, see Vazirmatn-OFL.txt.
Icons (embedded)  Lucide, ISC licence.
"@ | Set-Content -Encoding utf8 (Join-Path $Out "THIRD-PARTY.txt")

$files = Get-ChildItem $Out -Recurse -File
"{0}: {1:N1} MB unpacked, {2} files" -f $Out, (($files | Measure-Object Length -Sum).Sum / 1MB), $files.Count

# 5) Optional Inno Setup installer + sha256
if ($BuildInstaller) {
    $iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
    if (-not $iscc) {
        $fallback = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
        if (Test-Path $fallback) { $iscc = $fallback } else { throw "ISCC.exe (Inno Setup 6) not found" }
    }
    $cargoToml = Get-Content (Join-Path $root "rust\Cargo.toml") -Raw
    if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "could not read version from rust/Cargo.toml" }
    $appVer = $Matches[1]
    New-Item -ItemType Directory -Force $InstallerOut | Out-Null
    $srcAbs = (Resolve-Path $Out).Path
    $outAbs = (Resolve-Path $InstallerOut).Path
    & $iscc "/DAppVersion=$appVer" "/DSourceDir=$srcAbs" "/DOutputDir=$outAbs" (Join-Path $root "rust\installer\onyxview.iss")
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed (exit code $LASTEXITCODE)" }
    $setup = Join-Path $outAbs "OnyxView-$appVer-Setup.exe"
    if (-not (Test-Path $setup)) { throw "installer not produced: $setup" }
    $setupHash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
    "$setupHash  $(Split-Path -Leaf $setup)" | Set-Content -Encoding ascii "$setup.sha256"
    $mb = (Get-Item $setup).Length / 1MB
    Write-Host ("Installer: {0} ({1:N1} MB, sha256 {2})" -f $setup, $mb, $setupHash)
}
