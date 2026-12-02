# Building OnyxView

OnyxView is a Rust app (`rust/`). The Python/PySide6 version it replaced is
in release [v1.0.1](https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1)
and in the git history (before the Rust-only commit on `rust/port`).

## Local build (Windows)

Needs Rust stable with the MSVC toolchain (`rustup`), and `7z` on PATH for
packaging.

```powershell
cd rust
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked             # unit tests + the recorded parity cases
cargo build --release --locked
cd ..
pwsh rust/scripts/package.ps1 -Exe rust/target/release/onyxview.exe -Out dist/OnyxView
```

The app is then `dist\OnyxView\OnyxView.exe`, next to `libvlc.dll`,
`libvlccore.dll`, the trimmed `plugins\` folder, the licence files and
`scripts\register_open_with.ps1`. `package.ps1` downloads VideoLAN's win64
VLC 3.0.24 (`rust/scripts/libvlc.env` pins version, URL and sha256), refuses
a checksum mismatch, fails when a plugin a feature depends on is missing and
regenerates the plugin cache. The exe embeds its icon
(`rust/assets/icon.ico`, the build fails without it), the Lucide icons and
the Vazirmatn font. The icon is drawn in `rust/assets/icon.svg` (48 px and
up) and `icon-small.svg` (16-32 px); `python rust/tools/make_icon.py`
(needs `resvg-py` and `pillow`) renders `icon.png` and the 7-size
`icon.ico` from them.

To test the built app on sample media like CI does:

```powershell
pip install pillow pillow-heif imageio-ffmpeg
python rust/tools/make_samples.py selftest-media
$env:ONYXVIEW_SELFTEST = "$PWD\selftest-report.json"
dist\OnyxView\OnyxView.exe "$PWD\selftest-media"   # exits 0 when every file passed
```

## CI

`.github/workflows/rust.yml` runs on pushes to `main` and `rust/port` and on
pull requests (Windows runner): format check, clippy, tests, release build,
packaging, sample media (`make_samples.py`; the run fails when one of the
promised formats could not be made), the headless self-test of the built exe,
a GUI smoke run (window opens, draws video frames, dark theme active), and the
zip as artifact `OnyxView-rust-win64`. The job summary prints the unpacked
and zip size.

## Release (one file, built by CI)

1. Set `version` in `rust/Cargo.toml` (and run `cargo check` so
   `Cargo.lock` follows), add the version to `CHANGELOG.md`, and write the
   release notes in `docs/release-notes/v<version>.md`.
2. Make sure the Rust workflow is green on `main`.
3. Tag and push: `git tag v2.0.0 && git push origin v2.0.0`. The tag must
   match the Cargo version, or the release workflow stops.
4. `.github/workflows/release.yml` runs `rust.yml` for the tag and attaches
   **one** file, `OnyxView-<version>-win64.zip`, to the GitHub Release for
   that tag. It creates the release if it does not exist yet, with the notes
   file, published (not a draft or pre-release) and marked **Latest**.

Do **not** split the build into `.partNN.rar` / `.001` volumes: a GitHub
release asset may be up to 2 GB, and the zip is about 33 MB (72 MB
unpacked). Never commit build output (`dist/`, `target/`, archives);
`.gitignore` blocks it.

To rebuild an existing tag: Actions → Release → Run workflow → enter the tag.

## Notes

1. Ship the **one-folder** build (the zipped `OnyxView` folder): libVLC
   loads its plugins from `plugins\` next to the exe.
2. The exe is not code-signed; SmartScreen asks once (More info → Run anyway).
3. `rust/tools/record_cases.py` recorded the Python app's behaviour into
   `rust/tests/cases/*.jsonl`. It imports the Python package, so it only runs
   on a checkout from before the Rust-only commit; the recorded cases stay
   and `cargo test` replays them.
