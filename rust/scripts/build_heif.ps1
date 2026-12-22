# Build LGPL/BSD HEIC+AVIF runtime DLLs from sha256-pinned official source tarballs:
#   libde265.dll (LGPL-3.0+), dav1d.dll (BSD-2-Clause), heif.dll (LGPL-3.0+).
# x265 / x264 / encoders are disabled explicitly.
#   pwsh rust/scripts/build_heif.ps1 -Out build/heif
param(
    [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = "Stop"

$cfg = @{}
Get-Content (Join-Path $PSScriptRoot "libheif.env") | Where-Object { $_ -match '^\w+=' } |
    ForEach-Object { $k, $v = $_ -split '=', 2; $cfg[$k] = $v }

function Fetch-Verified([string]$Url, [string]$Sha256, [string]$File) {
    if (-not (Test-Path $File)) {
        Invoke-WebRequest -Uri $Url -OutFile $File
    }
    $got = (Get-FileHash $File -Algorithm SHA256).Hash.ToLower()
    if ($got -ne $Sha256.ToLower()) {
        Remove-Item $File -Force -ErrorAction SilentlyContinue
        throw "sha256 mismatch for $Url (got $got, expected $Sha256)"
    }
}

$work = Join-Path ([IO.Path]::GetTempPath()) "onyxview-heif-$($cfg.LIBHEIF_VERSION)-$($cfg.LIBDE265_VERSION)-$($cfg.DAV1D_VERSION)"
New-Item -ItemType Directory -Force $work | Out-Null
$prefix = Join-Path $work "prefix"
New-Item -ItemType Directory -Force $prefix | Out-Null

$de265Tar = Join-Path $work "libde265.tar.gz"
$dav1dTar = Join-Path $work "dav1d.tar.xz"
$heifTar  = Join-Path $work "libheif.tar.gz"
Fetch-Verified $cfg.LIBDE265_URL $cfg.LIBDE265_SHA256 $de265Tar
Fetch-Verified $cfg.DAV1D_URL    $cfg.DAV1D_SHA256    $dav1dTar
Fetch-Verified $cfg.LIBHEIF_URL  $cfg.LIBHEIF_SHA256  $heifTar

$de265Src = Join-Path $work "libde265-$($cfg.LIBDE265_VERSION)"
$dav1dSrc = Join-Path $work "dav1d-$($cfg.DAV1D_VERSION)"
$heifSrc  = Join-Path $work "libheif-$($cfg.LIBHEIF_VERSION)"

if (-not (Test-Path $de265Src)) {
    tar -xf $de265Tar -C $work
    if ($LASTEXITCODE -ne 0) { throw "failed to extract libde265" }
}
if (-not (Test-Path $dav1dSrc)) {
    7z x -y "-o$work" $dav1dTar | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "failed to decompress dav1d.tar.xz" }
    $dav1dRaw = Join-Path $work "dav1d.tar"
    tar -xf $dav1dRaw -C $work
    if ($LASTEXITCODE -ne 0) { throw "failed to extract dav1d.tar" }
}
if (-not (Test-Path $heifSrc)) {
    tar -xf $heifTar -C $work
    if ($LASTEXITCODE -ne 0) { throw "failed to extract libheif" }
}

# 1) libde265 (LGPL-3.0+, decoder only)
$de265Build = Join-Path $work "build-de265"
cmake -S $de265Src -B $de265Build -DCMAKE_BUILD_TYPE=Release `
    -DCMAKE_INSTALL_PREFIX="$prefix" `
    -DBUILD_SHARED_LIBS=ON `
    -DENABLE_DECODER=ON `
    -DENABLE_ENCODER=OFF `
    -DENABLE_SDL=OFF `
    -DENABLE_SHERLOCK265=OFF
if ($LASTEXITCODE -ne 0) { throw "cmake configure libde265 failed" }
cmake --build $de265Build --config Release --parallel
if ($LASTEXITCODE -ne 0) { throw "cmake build libde265 failed" }
cmake --install $de265Build --config Release
if ($LASTEXITCODE -ne 0) { throw "cmake install libde265 failed" }

# 2) dav1d (BSD-2-Clause, AV1 decoder)
$dav1dBuild = Join-Path $work "build-dav1d"
meson setup $dav1dBuild $dav1dSrc --prefix="$prefix" --buildtype=release `
    -Ddefault_library=shared `
    -Denable_tools=false `
    -Denable_tests=false `
    -Denable_examples=false `
    -Denable_asm=false
if ($LASTEXITCODE -ne 0) { throw "meson setup dav1d failed" }
meson compile -C $dav1dBuild
if ($LASTEXITCODE -ne 0) { throw "meson compile dav1d failed" }
meson install -C $dav1dBuild
if ($LASTEXITCODE -ne 0) { throw "meson install dav1d failed" }

# 3) libheif (LGPL-3.0+, only libde265 + dav1d decoders, no GPL encoders)
$heifBuild = Join-Path $work "build-heif"
cmake -S $heifSrc -B $heifBuild -DCMAKE_BUILD_TYPE=Release `
    -DCMAKE_INSTALL_PREFIX="$prefix" `
    -DCMAKE_PREFIX_PATH="$prefix" `
    -DBUILD_SHARED_LIBS=ON `
    -DENABLE_PLUGIN_LOADING=OFF `
    -DWITH_LIBDE265=ON `
    -DWITH_LIBDE265_PLUGIN=OFF `
    -DWITH_DAV1D=ON `
    -DWITH_DAV1D_PLUGIN=OFF `
    -DWITH_X265=OFF `
    -DWITH_X264=OFF `
    -DWITH_AOM_DECODER=OFF `
    -DWITH_AOM_ENCODER=OFF `
    -DWITH_OpenH264_DECODER=OFF `
    -DWITH_LIBSHARPYUV=OFF `
    -DWITH_EXAMPLES=OFF `
    -DWITH_EXAMPLE_HEIF_THUMB=OFF `
    -DWITH_EXAMPLE_HEIF_VIEW=OFF `
    -DWITH_GDK_PIXBUF=OFF `
    -DBUILD_TESTING=OFF `
    -DBUILD_DOCUMENTATION=OFF `
    -DWITH_HEADER_COMPRESSION=OFF
if ($LASTEXITCODE -ne 0) { throw "cmake configure libheif failed" }
cmake --build $heifBuild --config Release --parallel
if ($LASTEXITCODE -ne 0) { throw "cmake build libheif failed" }
cmake --install $heifBuild --config Release
if ($LASTEXITCODE -ne 0) { throw "cmake install libheif failed" }

# Collect DLLs and license texts into $Out
New-Item -ItemType Directory -Force $Out | Out-Null
Get-ChildItem (Join-Path $prefix "bin") -Filter "*.dll" | Copy-Item -Destination $Out -Force
$x265 = Get-ChildItem $Out -Filter "*x265*"
if ($x265) { throw "refusing to bundle GPL x265 DLL: $($x265.Name -join ', ')" }

Copy-Item (Join-Path $heifSrc "COPYING") (Join-Path $Out "libheif-COPYING.txt") -Force
Copy-Item (Join-Path $de265Src "COPYING") (Join-Path $Out "libde265-COPYING.txt") -Force
Copy-Item (Join-Path $dav1dSrc "COPYING") (Join-Path $Out "dav1d-COPYING.txt") -Force

$manifest = Get-ChildItem $Out -Filter "*.dll" | Sort-Object Name | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
}
$manifest | Set-Content -Encoding utf8 (Join-Path $Out "heif-sha256.txt")
Write-Host "Built LGPL/BSD HEIF+AVIF DLLs in ${Out}:"
$manifest | ForEach-Object { Write-Host "  $_" }
