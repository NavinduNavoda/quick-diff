# Quick Diff v0.1.0: build report

## What was built

`qd` (Quick Diff) is a Rust TUI (ratatui + crossterm) that shows a git repo's file tree and the diff of the selected file vs `HEAD`, with in-place editing, live file watching and language-server features. All eight milestones of `docs/spec/main-spec.md` are done. Each passed its gate (fmt, clippy `-D warnings`, `cargo test`, the whole tuistory e2e suite) and is tagged `m1` … `m8`.

| Milestone | Delivered |
|---|---|
| 1 Skeleton & read-only diff | CLI, terminal setup/teardown with panic-safe restore, theme tokens, repo discovery, tree, unified diff with syntax colors, title rows, bottom bar |
| 2 Navigation & views | Hunks mode, split view, directory view, changed-only filter, `n`/`N`, `]`/`[`/`▲`/`▼` (never page-scrolls), narrow/tiny layouts, mouse, divider drag, help overlay, state file |
| 3 Live watching | notify + 80 ms debounce, `.git` meta and gitignore filtering, flashes, ancestor expansion, HEAD rescans, `w` pause/resume |
| 4 Editor | Buffers, grapheme/word movement, selections, grouped undo/redo, clipboard (OSC 52 + arboard), indentation, live diff, atomic save, quit dialog, conflict banner, read-only cases |
| 5 LSP core | Hand-written JSON-RPC framing, lazy per-root servers, utf-8/utf-16 negotiation, incremental sync, restart policy, diagnostics (undercurl, `●` marker, popup, counts, tree colors) |
| 6 Completion | Debounced and cancelled requests, string/comment suppression, ranking, popup with flip, kind icons, docs panel via resolve, snippets, additional edits as one undo step |
| 7 Hover & definition | Ctrl+K and mouse hover, diagnostics on mouse hover, go to definition with tree reveal past the filter, picker for several results, outside-repo files read-only, jump stack |
| 8 Polish & release | Config overrides, every CLI flag, 256-color fallback, performance checks, README, LTO release and static musl binaries |

About 13k lines of Rust (including tests) plus the TypeScript e2e suite and a fake language server.

## Tests

| Layer | Count |
|---|---|
| Unit tests (modules: diff, split, syntax, tree, editor ops/cursor/undo, LSP framing and encodings, registry, completion, hover, config, theme, backend) | 70 |
| App tests on git2-built temp repos (behaviour, integration with the real watcher, mouse, editor flows) | 55 |
| Snapshot tests (`insta` + `TestBackend`, 120×40 and 70×30: modified file, hunks, split, directory, changed filter, narrow overlay, completion below/flipped, dirty buffer, conflict banner) | 11 test functions, 19 snapshots |
| Performance checks (`--ignored`, release) | 2 |
| End-to-end tuistory tests (`e2e/m1`…`m8`, real binary, fake LSP) | 77, plus 1 gopls smoke test (skipped here: gopls isn't installed) |

Performance (release build, this machine):
- First frame on a 10k-file repo: **36 ms** (budget 150 ms). The full status scan runs in the background (84 ms).
- Diff recompute + re-render per keystroke on a 5,000-line file: **≈2.4 ms** (budget 8 ms).

## Deviations from the spec

All of these are recorded with their reasons in `DECISIONS.md`. The notable ones:
- **Live diff:** recomputed once per batch of input messages (before rendering) instead of on a 30 ms timer. The `DebouncedDiff` message isn't needed.
- **`DiffOp`:** stores line numbers rather than `text_range`.
- **Tabs:** render as exactly `tab_width` spaces, not to tab stops.
- **`Tab` with no selection:** indents the line, as the spec's table says, rather than inserting at the cursor.
- **Conflict banner keys** `r`/`k` work outside edit mode (in edit mode they type).
- **Outside-repo definition targets:** shown under a synthetic `(outside repo)/` tree folder, read-only.
- **Tree width drag range:** 24 columns to 60% of the width (§8). §6.2's "minimum 30" is treated as a recommendation.
- **Toolchain:** Rust 1.100.1 via rustup; Bun 1.4.5; tuistory 0.12.0. Dependencies are optimized in the dev profile (unoptimized fancy-regex stalled the debug binary).

## Known issues and limits

- **Highlighting deep into large files:** the first time you view lines thousands of rows down, syntect (fancy-regex, as the spec requires) has to parse everything above them once, which can take ~0.8 s for 2,500 lines. Later edits are incremental and fast. Tree-sitter or background highlighting (a v2 option) would remove this.
- **Undercurl and underline colors** are enabled by guessing the terminal (kitty, WezTerm, foot, Alacritty, Ghostty, Contour, VTE); other terminals get a plain underline in the severity color.
- **Rename detection** isn't done (a spec non-goal): renames show as delete + add.
- **Real-server testing:** only the fake LSP is exercised here. The gopls smoke test is skipped when gopls isn't installed.
- **aarch64 binary:** built (static, stripped) but not executed here.
- **§17 assumptions** (explicit save, `?` help, diagnostic counts in the bar, default servers, 5 MB read-only limit, MIT license) still need the user's confirmation.

## How to run it

```sh
cargo install --path .          # or: cargo build --release
qd [PATH]                       # inside a git repo

# full gate
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo build && (cd e2e && bun install && bun test)
cargo test --release -- --ignored perf --nocapture

# release binaries (needs cargo-zigbuild + zig)
./scripts/build-release.sh
```
