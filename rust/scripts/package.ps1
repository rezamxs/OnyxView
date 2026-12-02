# Assemble the portable OnyxView folder: the Rust exe + the libVLC it plays
# video/audio with (VideoLAN's own win64 build, checksum-verified), trimmed to
# the plugins a local-file viewer needs.
#   pwsh rust/scripts/package.ps1 -Exe rust/target/release/onyxview.exe -Out dist/OnyxView
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)   # repo root
$cfg = @{}
Get-Content (Join-Path $PSScriptRoot "libvlc.env") | Where-Object { $_ -match '^\w+=' } |
    ForEach-Object { $k, $v = $_ -split '=', 2; $cfg[$k] = $v }

# 1) libVLC, verified against VideoLAN's published sha256
$cache = Join-Path ([IO.Path]::GetTempPath()) "onyxview-vlc-$($cfg.VLC_VERSION)"
$archive = "$cache.7z"
if (-not (Test-Path $archive)) { Invoke-WebRequest -Uri $cfg.VLC_URL -OutFile $archive }
$hash = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
if ($hash -ne $cfg.VLC_SHA256) { Remove-Item $archive; throw "libVLC checksum mismatch: $hash" }
if (-not (Test-Path $cache)) { 7z x -y "-o$cache" $archive | Out-Null }
$vlc = Join-Path $cache "vlc-$($cfg.VLC_VERSION)"

# 2) the folder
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
          # libVLC's own output into the app's window (the default): Direct3D 11,
          # Direct3D 9 on older GPUs/drivers, GDI as the last resort; "drawable"
          # hands libVLC the window set with libvlc_media_player_set_hwnd
          "video_output\libdirect3d11_plugin.dll", "video_output\libdirect3d9_plugin.dll",
          "video_output\libwingdi_plugin.dll", "video_output\libdrawable_plugin.dll",
          "video_filter\libtransform_plugin.dll", "video_filter\libblend_plugin.dll", "text_renderer\libfreetype_plugin.dll",
          "misc\libxml_plugin.dll",
          # hardware decoding: copy DXVA2 / D3D11VA surfaces back to RAM for vmem
          "d3d9\libdirect3d9_filters_plugin.dll", "d3d11\libdirect3d11_filters_plugin.dll"
foreach ($p in $single) {
    $dst = Join-Path $Out "plugins\$(Split-Path -Parent $p)"
    New-Item -ItemType Directory -Force $dst | Out-Null
    Copy-Item (Join-Path $vlc "plugins\$p") $dst
}
# Fail the build when a plugin a feature depends on is missing (names as in
# VLC 3.0.24's win64 plugins\ tree): subtitles (text, ASS, WebVTT, sidecar
# demux, rendering), the containers of the CI samples, hardware decoding
# with its surface converters, RGBA conversion and subtitle blending.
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

# 3) licences and the Open-with helper
Copy-Item (Join-Path $root "LICENSE") $Out
Copy-Item (Join-Path $vlc "COPYING.txt") (Join-Path $Out "libvlc-COPYING.txt")
Copy-Item (Join-Path $root "rust\assets\Vazirmatn-OFL.txt") $Out
New-Item -ItemType Directory -Force (Join-Path $Out "scripts") | Out-Null
Copy-Item (Join-Path $root "scripts\register_open_with.ps1") (Join-Path $Out "scripts")
@"
OnyxView $((Get-Item $Exe).VersionInfo.ProductVersion) - third-party software in this folder

libvlc.dll, libvlccore.dll, plugins\  VLC media player $($cfg.VLC_VERSION) by VideoLAN, unmodified
    binaries from $($cfg.VLC_URL)
    (sha256 $($cfg.VLC_SHA256)). LGPL-2.1+ / GPL-2.0+, see libvlc-COPYING.txt.
    Source: https://download.videolan.org/pub/videolan/vlc/$($cfg.VLC_VERSION)/
Vazirmatn font (embedded in OnyxView.exe)  SIL Open Font License 1.1, see Vazirmatn-OFL.txt.
Icons (embedded)  Lucide, ISC licence.
"@ | Set-Content -Encoding utf8 (Join-Path $Out "THIRD-PARTY.txt")

$files = Get-ChildItem $Out -Recurse -File
"{0}: {1:N1} MB unpacked, {2} files" -f $Out, (($files | Measure-Object Length -Sum).Sum / 1MB), $files.Count
