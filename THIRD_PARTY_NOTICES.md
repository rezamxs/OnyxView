# Third-Party Notices

OnyxView is licensed under the [MIT License](LICENSE). This project includes or bundles the following third-party assets and libraries, each governed by its own license.

## Bundled assets in this repository

### Vazirmatn Font

- **Source:** https://github.com/rastikerdar/vazirmatn
- **Copyright:** Copyright 2015 The Vazirmatn Project Authors
- **License:** SIL Open Font License 1.1
- **Files:** `rust/assets/Vazirmatn-Regular.ttf`, full license text in [`rust/assets/Vazirmatn-OFL.txt`](rust/assets/Vazirmatn-OFL.txt)

### Lucide Icons

- **Source:** https://lucide.dev (https://github.com/lucide-icons/lucide)
- **Files:** `rust/assets/icons/*.svg`
- **License:** ISC License (portions from Feather Icons under MIT License)

```text
ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

## Runtime libraries bundled in release builds

Release installers built by `rust/scripts/package.ps1` include the following unmodified upstream libraries along with their license files (`THIRD-PARTY.txt`, `libvlc-COPYING.txt`, `libheif-COPYING.txt`, `libde265-COPYING.txt`, `dav1d-COPYING.txt`):

- **libVLC 3.0.24** (VideoLAN) — `libvlc.dll` and `libvlccore.dll` are LGPL-2.1+, and several bundled VLC plugins are GPL-2.0+. Source: https://download.videolan.org/pub/videolan/vlc/3.0.24/
- **libheif 1.23.7** (Struktur AG) — LGPL-3.0+, built without `x265`. Source: https://github.com/strukturag/libheif
- **libde265 1.1.3** (Struktur AG) — LGPL-3.0+. Source: https://github.com/strukturag/libde265
- **dav1d 1.5.5** (VideoLAN) — BSD-2-Clause. Source: https://code.videolan.org/videolan/dav1d

## Rust crate dependencies

Direct crates declared in [`rust/Cargo.toml`](rust/Cargo.toml) (`eframe`, `image`, `libloading`, `log`, `parking_lot`, `resvg`, `rfd`, `unicode-bidi`, `interprocess`, `lru`, `raw-window-handle`, `serde`, `serde_json`, `windows-sys`, `widestring`, `winresource`) and their transitive dependencies are checked in CI against the license policy in [`rust/deny.toml`](rust/deny.toml).
