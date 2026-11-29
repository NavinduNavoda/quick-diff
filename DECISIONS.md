# Decisions

Choices made where the spec (`docs/spec/main-spec.md`) is silent or ambiguous, plus any deviations from it.

## Tooling
- **Bun** is installed from npm (`bun@1.4.5`); `tuistory` is pinned to `0.12.0` in `e2e/package.json`.
- **git2** is built with `default-features = false` (no HTTPS/SSH, so no OpenSSL) plus `vendored-libgit2`. quickdiff never talks to remotes, and this keeps the static musl builds simple.
- tuistory sends `ctrl+space` as a plain space and `alt+←` as `ESC ESC [D`, so the e2e tests send the raw sequences for those (`\x00`, `CSI 1;3 D`); see `RAW` in `e2e/helpers.ts`.
- The distro Rust (1.94) has no clippy/rustfmt/musl targets, so the toolchain comes from **rustup** (stable 1.100.1, installed in `~/.cargo`). `rust-version = "1.100"` (MSRV = latest stable, as the spec asks).
