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

## Milestone 2
- **`[` / `▲` before a file's first hunk** goes to the previous changed file *at its last hunk*, the mirror image of `]`. (§9.3 only says "backwards".)
- **Next-change navigation may scroll past the normal end** so that a hunk near the end of a file can still sit at the top of the view. Regular scrolling (`j`, `End`, wheel) stops at the usual end.
- **In `full` context, a hunk "starts"** at its first context line (3 above the first change), the same row where its `@@` header would be in `hunks` mode.
- **`]`/`[` wrap around** at the last/first changed file, like `n`/`N`.
- **Precedence of the startup view and filter:** CLI flag > state file (last used) > config default. The tree width comes from the state file, falling back to `tree_width` in the config.
- **Directory view:** the diff title shows the directory path and its changed-file totals. `↑`/`↓` move a highlighted entry when the diff pane is focused, and `Enter` opens it (selects it in the tree and focuses the diff).
- **Help overlay** is scrollable (`j`/`k`, `PgUp`/`PgDn`) and closes on `Esc`, `?`, `q` or `Enter`. It stays above the bottom bar.
- **Dependencies are optimized in the dev profile** (`[profile.dev.package."*"] opt-level = 3`). Unoptimized syntect/fancy-regex took ~2 s to compile the Markdown grammar on first use, which made the debug build (used by the e2e suite) stall.

## Milestone 3
- **Watcher thread:** adding inotify watches walks the whole tree (including big ignored dirs like `target/`), so it runs on its own thread. When it's up it sends `WatchReady`, and the app runs one catch-up rescan so nothing that changed in the meantime is missed.
- **Filtering on the debouncer thread:** read-only access events and gitignored paths are dropped before they reach the UI, so a `cargo build` writing thousands of ignored files doesn't wake the app.
- **What flashes:** a path flashes when its content hash differs from what the app last saw, or its status/counts changed. Saving a file from quickdiff (disk content equal to the buffer's) never flashes. Rescans (HEAD moved, directory events, resume, watcher catch-up) flash every file whose status or counts changed.
- **Resuming with `w`** reloads clean buffers from disk and rescans, so edits made while paused show up at once.
- **Untracked file deleted while its buffer is dirty:** the buffer is kept (marked as a conflict) and the file stays in the tree as added, so unsaved work is never dropped.
- **Rescans are serialized:** one scan at a time, and a request that arrives during a scan queues exactly one more.

## Milestone 4
- **Tab with no selection indents the line** (spec: "indent/dedent the line or selection"), it doesn't insert at the cursor.
- **`Enter` in read mode** enters edit mode like `e` (there's no read-mode line cursor).
- **Tabs render as exactly `tab_width` spaces** (not to tab stops), the literal reading of §13.
- **Live diff** is recomputed once per batch of input messages, before rendering, instead of on a timer; that's always within the 30 ms budget.
- **Banner keys `r`/`k`** work outside edit mode (in edit mode they type); press `Esc` first.
- **Copy with no selection** copies the current line (VS Code behaviour); cut likewise.
- **Clipboard:** copy always emits OSC 52 and sets the internal register, plus arboard when a display exists; Ctrl+V reads arboard, falling back to the register.
- **Quit dialog** says "1 file" / "N files".

## Milestone 5
- **Messages are built with `serde_json::json!`** (the full `InitializeParams` struct is unwieldy); responses and notifications are parsed with `lsp-types` (`PublishDiagnosticsParams`, and completion/hover/definition types later).
- **Server stderr is discarded**; stdin/stdout traffic is logged at trace level.
- **Undercurl/underline-color support** is guessed from the terminal's identity (kitty, WezTerm, foot, Alacritty, Ghostty, Contour, VTE ≥ 0.51). There's no reliable query.
- **Diagnostics are stored in the server's encoding** and converted to char columns against the current line text when drawn. An empty range is underlined as one character.
- **The diagnostic popup** (3 rows with its border) appears below the cursor line, or above it when there's no room. Mouse-hover diagnostics come with hover in milestone 7.
- **Clean files with errors** have no status letter, so the tree shows a red `●` instead.
- **On quit** the app sends didClose, `shutdown` and `exit`, then waits 100 ms for delivery before the runtime stops (any leftover process is killed on drop).
- **Crash tests** use `FAKE_LSP_CRASH_ON_OPEN=1`, which makes the fake server exit on didOpen.

## Milestone 6
- **Timers** (completion delay, resolve delay, later hover) are short tokio sleeps that send `Msg::Timer`. Each carries a generation number, so stale timers do nothing.
- **A completion textEdit's range end** is extended to the current cursor, because the user may have typed more characters after the request went out.
- **Additional edits that overlap the main edit are dropped.**
- **Snippet stops** shift by the change in document length when you move to the next one (edits inside the current placeholder). Nested placeholders keep only their text.
- **Docs panel:** markdown is reduced to plain text (headings, `**`, backticks stripped), fenced code is highlighted with the fence's language, and it shows up to 10 lines.
- **The pseudo-line after a final newline** is never a cursor position (it has no row in the diff); the cursor clamps to the end of the last line unless something is selected.

## Milestone 7
- **Files outside the repo** (for example the Go module cache) appear in the tree under a synthetic `(outside repo)/` folder, shown as unchanged and read-only. Trying to edit one toasts `outside the repo — read-only`.
- **Revealing past the filter:** a file opened by go to definition stays visible under `changed only` while it's selected (the tree "pins" it).
- **Ctrl+K on a diagnostic** shows the full diagnostic at once, then merges it with the LSP hover text when the response arrives.
- **Mouse hover** closes as soon as the mouse moves to another cell; a keyboard hover closes on cursor moves and edits.
- **Read-only definition targets** are scrolled into place (a third down) without entering edit mode.

## Milestone 8
- **Static musl builds use `cargo-zigbuild`** (zig as the cross C compiler for the vendored libgit2), from `scripts/build-release.sh` and the tag-triggered release workflow. Both binaries were built here; the aarch64 one wasn't run (no emulator available).
- **Release profile:** `lto = true`, `codegen-units = 1`, `strip = true`.
- **Performance checks are `#[ignore]`d tests** (`cargo test --release -- --ignored perf`), because debug-build timings say nothing about the budgets.
- **License:** MIT, the default from §17 (still to be confirmed).
- **The screenshot** (`docs/screenshot.png`) was captured with `tuistory screenshot` on the e2e fixture repo.

## After v0.1.0
- **The binary installs as `qd`** (user request), instead of `quickdiff` plus an optional `qd` alias. The product is still Quick Diff, and the crate, config/state/log directories (`quickdiff/`) and terminal title keep that name. Messages, `--help` and `--version` say `qd`, and the not-a-repo error is `qd: not a git repository: <path>`.
- **Unchanged binary or non-UTF-8 files** are detected when selected (the status scan only checks changed files). The view shows `binary file (N KB) — can't show as text` or `not UTF-8 text (N KB) — can't show as text` instead of trying to render them; unreadable files say `can't read this file`.
- **Unchanged files show only the new line-number column** (user request): both numbers would always be equal. Changed, added and deleted files keep both columns; an unchanged file grows the old column as soon as an edit changes it.

## Integrated terminal (after v0.1.0)
- **Crates:** `portable-pty` (the shell on a PTY) and `vt100` (screen emulation and scrollback). A reader thread forwards PTY output as `Msg::TermOutput`.
- **Ctrl+J** opens the panel and focuses it; with the terminal focused it hides the panel; with the panel open but another pane focused it focuses the terminal. Hiding keeps the shell running; `exit` closes the panel and the next Ctrl+J starts a new shell. Ctrl+J is never sent to the shell (bash treats it like Enter anyway).
- **Focus:** while the terminal is focused, every other key (including `q`, `Tab`, Alt+arrows) goes to the shell, as in VS Code. Click the tree or diff to move focus back, or press Ctrl+J.
- **Panel:** spans the full width above the bottom separator, headed by `─ Terminal ─` (title in accent when focused) joined to the tree divider. Default height is 35% of the screen (at least 8 rows); dragging the header resizes it (header + 3 rows minimum, panes keep 5 rows), and the height is saved in `state.toml`.
- **Shell:** `$SHELL` (or the passwd default) in the repo root, with `TERM=xterm-256color`, `COLORTERM=truecolor` and `QUICKDIFF_TERMINAL=1`. Keys are re-encoded xterm-style (application cursor mode honoured); paste is bracketed when the program asks for it. No mouse reporting to programs in the terminal.
- **Releases use release-please** (`release-type: rust`, tags `vX.Y.Z`, pre-1.0 breaking changes bump the minor), bootstrapped at the `v0.1.0` commit. The release workflow builds the static musl binaries only when a release is created, and uploads them with `SHA256SUMS`. The old tag-triggered release workflow is gone.
- **CI is manual** (`workflow_dispatch`), at the user's request.
- **Install script:** `install.sh` (POSIX sh) downloads `releases/latest/download/qd-<target>` and verifies it against `SHA256SUMS` when `sha256sum` is available. It installs to `~/.local/bin` unless `QD_INSTALL_DIR` is set; `QD_VERSION` pins a release, and `QD_BASE_URL` is for testing.

## Tree file operations (after v0.1.0)
- **Right-click menu:** folders get New file / New folder / Rename / Delete; files get Rename / Delete; empty tree space gets New file / New folder at the repo root. The menu opens at the click and takes ↑/↓/Enter, clicks, and closes on any other key or click.
- **Shortcuts:** `Ctrl+N` new file and `Ctrl+Shift+N` new folder, in the selected folder (or the selected file's folder); `F2` renames the selection. They work in edit mode too (leaving it first). Without the kitty keyboard protocol, terminals send `Ctrl+Shift+N` as `Ctrl+N`.
- **Names** are typed into a prompt popup. New file/folder names may contain `/` (creating intermediate folders); rename takes a plain name. Empty names, `.`, `..`, `.git` and existing paths are refused with a toast, and the prompt stays open to fix it.
- **New files open in edit mode** right away. New empty folders stay visible in the tree (git doesn't track empty folders) until they're deleted or gain files.
- **Rename moves open buffers**, unsaved edits included, and closes/reopens them with the language server. No rename detection, so the old path shows as deleted and the new one as added until committed.
- **Delete** always asks first (`Delete <path>? [y]es [n]o`, with the file count for folders). It removes from disk directly, not to a trash folder. Open buffers under the path are dropped.
- **After each operation** the app rescans synchronously, so the tree and statuses are right immediately. Files under `(outside repo)/` can't be changed.

## Color themes (after v0.1.0)
- **Built-in themes:** Quick Diff (the spec's palette, default), One Dark, Night Owl and GitHub Dark. Each is a full palette for the spec's color tokens, modelled on the original editor theme. The mapping is by role: keywords → `accent_400`, functions → `accent_300`, strings → `str`, numbers and modified status → `mod`, diff backgrounds as tints of add/del over the background.
- **Ctrl+T** opens the picker (not while the terminal panel has focus, where Ctrl+T goes to the shell). ↑/↓/wheel preview live, Enter or a click keeps the theme, Esc or a click outside reverts.
- **Precedence:** the last pick (`state.toml`, `theme`) > `color_theme` in `config.toml` > the default. Unknown ids fall back to the default. `[theme]` token overrides apply on top of any theme.

## Diff scrollbar (after v0.3.1)
- **A one-column scrollbar** on the right edge of the diff pane, shown only when the content is taller than the view. The content is drawn one column narrower while it's shown, so nothing hides under it (including the editor cursor).
- **Looks:** track `│` in `border`, thumb `█` in `lineno` (`dim` while dragging). The thumb size is proportional to the visible share, at least one row. After next-change navigation scrolls past the end, the thumb stays at the bottom.
- **Mouse:** clicking above or below the thumb pages (80% of the view, like `PgUp`/`PgDn`); dragging the thumb scrolls proportionally, keeping the grabbed point under the mouse. Clicking it doesn't leave edit mode.

## File-tree icons (after v0.3.1)
- **Three sets, switchable with Ctrl+K** (user's request): **None** (the default, so the tree looks as before unless you opt in), **Symbols** and **Emoji**. The picker previews live, Enter keeps (saved in `state.toml`), Esc reverts. `icon_theme` in `config.toml` sets the default; the last pick wins over it.
- **Ctrl+K is the picker only outside edit mode.** In edit mode it stays hover (§11.4), and with the terminal focused it goes to the shell.
- **No Nerd Font needed** (the user doesn't have one): real logo icons need a patched font.
- **Symbols:** plain Unicode, one glyph per kind (`◆` code, `❯` shell, `#` styles, `{` JSON, `‹` markup, `⚙` config/build, `≡` docs, `¶` office docs, `◩` images, `♪` audio, `▶` video, `▣` archives, `▦` tables, `▤` databases, `ᴀ` fonts, `▪` binaries, `◌` lockfiles, `±` git, `≋` Docker, `§` license, `✓` tests, `$` env, `¤` keys, `◇` unknown), colored per language (fixed RGB, nearest xterm-256 without truecolor). Folders `■`/`□` in the folder color. Every glyph is one column wide with no emoji presentation; `∗` and `⌗` were dropped because some fonts lack them.
- **Emoji:** 📁/📂 folders, mascots where a language has one (🦀 Rust, 🐹 Go, 🐍 Python, ☕ Java, 💎 Ruby, 🐘 PHP/Gradle, 🌙 Lua…), color badges for others (🟨 JS, 🟦 TS, 🔵 C, 🟣 C++…), kind icons otherwise, 📄 unknown. Every icon is a single code point with default emoji presentation (two columns); emoji needing a variation selector (⚙️, 🖼️…) are avoided because terminals disagree on their width.
- **Both sets match the same way:** exact file name, test-file patterns, compound extensions, then about 200 extensions.
- **Tests read screens by column:** `buffer_text` skips the hidden half of two-column characters (as a terminal does), and the e2e helpers use `cells()` so indexes match screen columns.

## Ctrl+hover link underline (after v0.3.1)
- **Holding Ctrl while moving the mouse over an identifier** underlines it in the link color (`accent_300`), like VS Code before a Ctrl+click go to definition. It works in read and edit mode, on editable rows only (a `−` row has no definition target), and only when the file has a language server.
- **Terminals report Ctrl only with mouse events**, so the underline updates when the mouse moves: moving without Ctrl, any key or any click clears it. Releasing Ctrl without moving can't be detected.
- While the link is shown, the mouse-hover popup stays closed.
