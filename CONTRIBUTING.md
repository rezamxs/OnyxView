# Contributing to OnyxView

Contributions, bug reports, and focused pull requests are welcome.

## Reporting issues

When opening a bug report, please include:

- Your Windows version (10 or 11, 64-bit) and OnyxView version
- Media format and steps to reproduce
- Relevant lines from `%APPDATA%\OnyxView\onyxview.log` (remove any private file paths before posting)

## Local development

Requirements: Rust stable (MSVC toolchain on Windows). See [`docs/BUILD.md`](docs/BUILD.md) for full build and packaging instructions.

Before opening a pull request, run the checks from `rust/`:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

## Pull request guidelines

- Branch from `main` and keep each pull request focused on one fix or feature.
- Add or update unit/parity tests under `rust/tests/` when changing playlist, aspect ratio, subtitle, or playback logic.
- Update `README.md` and `README.fa.md` if user-facing behavior changes.
- Verify any new dependency against [`rust/deny.toml`](rust/deny.toml) and update [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) when adding bundled assets.
