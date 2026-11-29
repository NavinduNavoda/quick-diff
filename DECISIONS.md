# Decisions

Choices made where the spec (`docs/spec/main-spec.md`) is silent or ambiguous, plus any deviations from it.

## Tooling
- **Bun** is installed from npm (`bun@1.4.5`); `tuistory` is pinned to `0.12.0` in `e2e/package.json`.
- **git2** is built with `default-features = false` (no HTTPS/SSH, so no OpenSSL) plus `vendored-libgit2`. quickdiff never talks to remotes, and this keeps the static musl builds simple.
- tuistory sends `ctrl+space` as a plain space and `alt+←` as `ESC ESC [D`, so the e2e tests send the raw sequences for those (`\x00`, `CSI 1;3 D`); see `RAW` in `e2e/helpers.ts`.
- The distro Rust (1.94) has no clippy/rustfmt/musl targets, so the toolchain comes from **rustup** (stable 1.100.1, installed in `~/.cargo`). `rust-version = "1.100"` (MSRV = latest stable, as the spec asks).

## Milestone 1
- **Default selection:** after the first scan, the `[PATH]` file if given, otherwise the first changed file in tree order, otherwise nothing (a clean repo shows `working tree clean`).
- **First frame:** the tree starts from the index alone (fast), and a background thread runs the full status scan (untracked files, counts) and sends `ScanDone`. On a 10k-file repo this keeps the first frame under the 150 ms budget.
- **Op text:** `DiffOp` stores 1-based `old_no`/`new_no` and the renderer looks text up in the HEAD text or the rope, instead of storing a `text_range`. Both sides of every line stay addressable without copying.
- **Binary detection:** a NUL in the first 8000 bytes (git's rule) *or* invalid UTF-8, since the editor only handles UTF-8. Unchanged binaries say `binary file (N KB)`; added/deleted ones say `binary file added/deleted (N KB)`.
- **Line endings in the diff:** a CRLF file's HEAD text is normalized to LF the same way as the buffer, so line-ending style alone never shows as a change in the diff view. (The status counts still compare raw bytes.)
- **Custom backend:** `QdBackend` is ratatui's crossterm backend rewritten to emit undercurl (§11.2) and never query the cursor position (some terminals don't answer, and fullscreen apps don't need it).
- **Keyboard protocol:** the app pushes the kitty `DISAMBIGUATE_ESCAPE_CODES` flag (ignored by terminals that don't support it), so `Ctrl+Shift+Z`, `Ctrl+Backspace` and friends are distinguishable where possible.
- **Diff title in narrow layouts:** `+N −N` stays; only the `unified [s]` / `split [s]` toggle is hidden (split is unavailable there). Directories show their changed-files totals.
- **Status of a dirty file in the tree:** the letter is followed by `●` (`M●`).
- **Tree width:** the default is 34 and dragging clamps to [24, 60% of the width], per §8. §6.2's "minimum 30" is read as a recommendation, since §8 states the drag range explicitly.
- **`dead_code` allowed crate-wide** while later milestones' modules are still unwired. Removed in milestone 8.
