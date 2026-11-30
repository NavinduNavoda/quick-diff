# Quick Diff

Quick Diff (`qd`) is a small terminal tool for checking a git repo's diff and fixing it in place. It shows a live file tree with the changed files highlighted, and a diff of the selected file (working tree vs `HEAD`) that you can edit directly, with syntax highlighting and language-server support (completion, diagnostics, hover, go to definition). Files are watched, so changes from your editor, an AI agent or `git checkout` show up immediately.

![quickdiff showing a modified Go file](docs/screenshot.png)

Linux only (x86_64 and aarch64).

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/NavinduNavoda/quick-diff/main/install.sh | sh
```

This downloads the latest static build for your CPU (x86_64 or aarch64), checks its SHA-256, and installs `qd` to `~/.local/bin`. Set `QD_INSTALL_DIR` to install somewhere else, or `QD_VERSION=v0.2.0` for a specific release.

From source (needs Rust 1.100+):

```sh
cargo install --path .      # installs qd into ~/.cargo/bin
```

## Releases

Releases are managed by [release-please](https://github.com/googleapis/release-please). Every push to `main` updates a release PR from the Conventional Commits (version bump in `Cargo.toml`, `CHANGELOG.md`). Merging that PR tags the version, publishes the GitHub release, and attaches the static `qd-x86_64-unknown-linux-musl` and `qd-aarch64-unknown-linux-musl` binaries plus `SHA256SUMS` (built by `scripts/build-release.sh`). CI (`.github/workflows/ci.yml`) is manual: run it from the Actions tab.

## Usage

```
qd [PATH]                   # repo dir, or a file inside a repo (opens with that file selected)
  --split | --unified
  --hunks | --full
  --changed                 # start with the "changed only" filter
  --no-watch
  --no-lsp
  --log-level <level>       # default: info
  -V, --version / -h, --help
```

Exit codes: 0 for success, 1 for a usage error or not being in a repo, 2 for an internal error. Logs go to `$XDG_STATE_HOME/quickdiff/quickdiff.log`.

## Key bindings

Press `?` inside `qd` for the full list.

| Keys | Action |
|---|---|
| `Tab` | Toggle focus between Files and the diff |
| `Alt+←` / `Alt+→` | Focus Files / diff |
| `t` | Show or hide Files |
| `f` | Filter: all ↔ changed only |
| `s` | Unified ↔ split |
| `w` | Pause or resume file watching |
| `n` / `N` | Next / previous changed file |
| `]` / `[` (or `▼` / `▲`) | Next / previous change |
| `Ctrl+J` | Terminal: open (and focus) / focus / hide |
| `Ctrl+T` | Color theme picker (live preview) |
| `Ctrl+K` | File icon set: none / symbols / emoji (outside edit mode) |
| `?` | Help |
| `q`, `Ctrl+C` | Quit (asks first if there are unsaved changes) |

**Terminal:** `Ctrl+J` opens a shell in a panel at the bottom, in the repo root, like VS Code's panel. While it's focused every key goes to the shell; `Ctrl+J` hides it again (the shell keeps running), clicking a pane moves focus back, the wheel scrolls its history, and dragging the panel's top border resizes it (remembered). `exit` closes it.

**Files pane:** `↑`/`↓` or `k`/`j` move, `Home`/`End` jump, `→`/`Enter`/`Space` open, `←` collapses or goes to the parent.

**Icons:** the tree shows file and folder icons, with no Nerd Font needed. They're off by default; `Ctrl+K` (outside edit mode, where it's hover) picks a set, with live preview: **None** (default), **Symbols** (plain Unicode colored per language: `■`/`□` folders, `◆` code, `⚙` config, `≡` docs, `◩` images, `◇` unknown…) or **Emoji** (📁/📂 folders, 🦀 Rust, 🐹 Go, 🐍 Python, 🐳 Docker, 📄 unknown…, needs a color emoji font). The pick is remembered; `icon_theme` in the config sets the default.

**File operations:** right-click a folder for New file / New folder / Rename / Delete, a file for Rename / Delete, or empty tree space for a new file or folder at the root. Shortcuts: `Ctrl+N` new file and `Ctrl+Shift+N` new folder (in the selected folder, or the selected file's folder), `F2` rename. New-file names may include `/` to create folders on the way; deleting asks for confirmation. (`Ctrl+Shift+N` needs a terminal with the kitty keyboard protocol, otherwise it arrives as `Ctrl+N`; use the right-click menu there.)

**Diff pane (read mode):** `↑`/`↓`/`k`/`j` scroll, `PgUp`/`PgDn`/`Space` scroll 80%, `Home`/`End`, `←`/`→` scroll sideways, `e` or `Enter` (or a click) edits. Long files get a scrollbar on the right: click above or below the thumb to page, drag the thumb to scroll.

**Edit mode (VS Code-style):**

| Keys | Action |
|---|---|
| Arrows, `Home`/`End`, `PgUp`/`PgDn`, `Ctrl+Home`/`Ctrl+End` | Move (`Shift` extends the selection) |
| `Ctrl+←` / `Ctrl+→` | Word left / right |
| Drag, double-click, triple-click | Select (word, line) |
| `Ctrl+A` | Select all |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut / paste |
| `Ctrl+Z` / `Ctrl+Y` or `Ctrl+Shift+Z` | Undo / redo |
| `Tab` / `Shift+Tab` | Indent / dedent |
| `Ctrl+Backspace` | Delete a word |
| `Ctrl+S` | Save |
| `Ctrl+Space` | Completion |
| `Ctrl+K` | Hover (and the full diagnostic message) |
| `F12`, `Ctrl+click` | Go to definition (holding `Ctrl` over an identifier underlines it first) |
| `Ctrl+O` | Jump back |
| `Esc` | Close the popup, or leave edit mode |

## Configuration

`$XDG_CONFIG_HOME/quickdiff/config.toml`. Every key is optional; these are the defaults:

```toml
diff_context   = "full"      # "full" | "hunks"
default_view   = "unified"   # "unified" | "split"
default_filter = "all"       # "all" | "changed"
line_numbers   = true
tree_guides    = true
tree_width     = 34
truecolor      = "auto"      # "auto" | "always" | "never"
color_theme    = "quickdiff" # "quickdiff" | "one-dark" | "night-owl" | "github-dark"
icon_theme     = "none"      # "none" | "symbols" | "emoji"
tab_width      = 4
indent         = { default = "4 spaces", go = "tab", makefile = "tab" }

[theme]                      # override any color token, e.g.
# accent = "#9184d9"

[lsp.go]                     # set enabled = false to turn one off
command = "gopls"
```

Built-in language servers (each skipped if its binary isn't on `PATH`): gopls, rust-analyzer, typescript-language-server, pyright-langserver and clangd. Add others with `[lsp.<name>] command = "…"  args = […]  filetypes = ["ext", …]`.

**Themes:** `Ctrl+T` opens the theme picker: Quick Diff (default), One Dark, Night Owl and GitHub Dark. Moving through the list previews each theme live; `Enter` keeps it, `Esc` goes back. The pick is remembered and wins over `color_theme`; `[theme]` overrides apply on top of whichever theme is active.

The tree width and the last filter and view are remembered in `$XDG_STATE_HOME/quickdiff/state.toml`.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo build && (cd e2e && bun install && bun test)        # end-to-end tests (tuistory)
cargo test --release -- --ignored perf --nocapture        # performance checks
```

`DECISIONS.md` records the choices made where the spec was silent, `CHECKLIST.md` tracks each requirement, and `REPORT.md` summarizes the v0.1.0 build.

## Contributing

Bug reports, ideas and pull requests are welcome: see [CONTRIBUTING.md](./CONTRIBUTING.md). Report security problems privately, as [SECURITY.md](./SECURITY.md) describes.

## License

[MIT](./LICENSE)
