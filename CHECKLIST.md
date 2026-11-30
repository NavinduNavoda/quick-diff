# Spec checklist

One line per requirement, organized by spec section. `[x]` means implemented and verified (unit, snapshot, e2e or a manual tuistory check). The milestone that delivered it is in brackets.

## §1–§2 What it is / decisions
- [x] Opens in a git repo and shows a file tree plus a diff of the selected file [m1]
- [x] Diff base is the working tree (buffer contents when open) vs `HEAD` [m1]
- [x] Untracked, non-ignored files count as added; ignored files aren't listed [m1]
- [x] Binary name `quickdiff`, product name Quick Diff [m1]

## §3–§4 Stack / architecture
- [x] ratatui + crossterm: alternate screen, mouse capture, bracketed paste [m1]
- [x] tokio runtime; input thread and timers send messages to a single-threaded app loop [m1]
- [x] git2 with vendored libgit2; similar (Myers with deadline); ropey; unicode-width/segmentation; syntect default-fancy [m1]
- [x] Logs go to `$XDG_STATE_HOME/quickdiff/quickdiff.log`, never stdout/stderr while the TUI runs [m1]
- [x] Redraw only after a message changes state; only visible rows are drawn [m1]

## §5 Data model
- [x] `Status {Added, Modified, Deleted, Clean}`, `FileDiff {ops, hunks, add, del}`, `Hunk` with section [m1]
- [x] Tree holds every tracked file plus untracked non-ignored files; deleted files stay with `D` [m1]
- [x] Children sorted directories first, then case-insensitive alphabetical [m1]
- [x] Directory `changes` = number of changed files below [m1]

## §6.1 Colors
- [x] All tokens with the spec's hex values; syntax scope mapping (keyword/storage, functions, strings, numbers, comments) [m1]
- [x] Truecolor only when `COLORTERM` is truecolor/24bit or forced; otherwise nearest xterm-256, computed once [m1]

## §6.2 Wide layout
- [x] No pane boxes; one `│` divider in `border`; full-width `─` above the bar joined with `┴` [m1]
- [x] Files pane 34 columns by default [m1]
- [x] Files title: bold `Files` + `all [f]` in dim [m1]
- [x] Diff title: bold path, status word in status color, right-aligned `+N −N` and `unified [s]` for changed files [m1]
- [x] Focus shown only by title color (accent vs dim) [m1]
- [x] Bottom bar: `◧`/`▤` toggle, `⎇ branch` in accent_300, `i/N changed` or `N changed`, `+A −D` totals, `▲ ▼` on the right [m1]
- [x] Bottom bar never shows key hints, mode badge, path, watcher label or last-changed file [m1]
- [x] Terminal title set with OSC 2 to `quickdiff — <repo dir name>` [m1]

## §6.4 Tree rows
- [x] Guides `│ ` per depth in border; `▾`/`▸` arrows in dim; 2 spaces for files [m1]
- [x] Dir names `name/` in accent_300; files colored by status [m1]
- [x] Right column: status letter in status color; dirs `•N` in dim [m1]
- [x] Selected row bg accent_900 (tree focused) / sel_dim (unfocused) [m1]
- [x] Every directory containing changes expanded by default [m1]

## §6.5 Unified diff
- [x] Columns: old no (5) | new no (5) | space | sign (3, centered) | code [m1]
- [x] `+` in add, `−` (U+2212) in del; add_bg / del_bg across the full row [m1]
- [x] Code syntax-highlighted over the row background [m1]
- [x] Long lines don't wrap; horizontal scroll with ←/→ in read mode [m1]
- [x] `full` context: whole file, no hunk headers [m1]
- [x] Unchanged files: whole file, no signs or backgrounds [m1]
- [x] Deleted files: old content in del style [m1]
- [x] Binary files: centered dim `binary file changed (N KB → M KB)` [m1]
- [x] Clean repo with nothing selected: centered dim `working tree clean` [m1]

## §9 Keys (milestone 1 subset)
- [x] `Tab` toggles focus; `Alt+←`/`Alt+→` focus Files/diff [m1]
- [x] Tree: `↑`/`↓`/`j`/`k`, `Home`/`End`, `→`/`Enter`/`Space` open, `←` collapse/parent [m1]
- [x] Selecting a file shows its diff immediately; the tree keeps focus until the file is opened [m1]
- [x] Diff read mode: `↑`/`↓`/`j`/`k`, `PgUp`/`PgDn`/`Space` (80%), `Home`/`End` [m1]
- [x] `q`/`Ctrl+C` quit; `t` shows/hides Files [m1]

## §10 Git
- [x] `Repository::discover` from the CLI path; not a repo → `qd: not a git repository: <path>`, exit 1 [m1]
- [x] Empty repo with no HEAD: every file is added [m1]
- [x] Status compares working content with the HEAD blob; git2 status finds candidates (untracked included, ignored excluded) [m1]
- [x] Submodules show as one row that can't be opened [m1]
- [x] Branch: shorthand name, or 7-char SHA when detached [m1]

## §12 CLI
- [x] `[PATH]`, `--split/--unified`, `--hunks/--full`, `--changed`, `--no-watch`, `--no-lsp`, `--log-level`, `-V/--version`, `-h/--help` parsed [m1]
- [x] Exit codes: 0 ok, 1 usage error / not a repo, 2 internal error (printed after the terminal is restored) [m1]

## §13 Quality
- [x] Panic hook and SIGINT/SIGTERM/SIGHUP restore the terminal (alt screen, cursor, raw mode, mouse) [m1]
- [x] `Ctrl+Z` outside edit mode suspends via SIGTSTP and redraws on resume [m1]
- [x] First frame doesn't wait for git status (index-only tree first, full scan in the background) [m1]

## §6.3 Narrow / tiny
- [x] Narrow (<90): tree hidden by default; `t` / `▤` opens it as a full-height overlay from the left with a `│` divider [m2]
- [x] Opening a file closes the overlay [m2]
- [x] Narrow: branch hidden, split unavailable (unified forced), `[s]` toggle hidden [m2]
- [x] Tree rows stay 1 row high [m2]
- [x] Tiny (<58): diff title shows only the file name; old line-number column hidden [m2]

## §6.4 Tree (milestone 2)
- [x] `tree_guides = false` uses 2 spaces per level [m2]
- [x] Filter `f`: all ↔ changed only (hides unchanged files and dirs); clicking the label toggles it [m2]
- [x] Switching to changed only with an unchanged file selected selects the first changed file [m2]

## §6.5–§6.6 Views
- [x] `hunks` context: 3 lines of context, `@@ -a,b +c,d @@ <section>` header in accent_300 on accent_900, 1 blank row between hunks [m2]
- [x] Hunk section = nearest preceding func/type/impl line, trimmed (imports/statements excluded) [m2]
- [x] Directory selected: dim `changed under this folder` / `nothing changed under this folder`, then `<letter>  <rel path>  +N  −N` rows with 5-column right-aligned counts [m2]
- [x] Directory rows are clickable and `Enter` opens them (↑/↓ move the highlighted row) [m2]
- [x] Split: two equal halves with a `│` divider; old side left (number, sign, code), new side right [m2]
- [x] Split: `−` runs paired with following `+` runs; shorter side padded with empty_bg; context on both sides [m2]
- [x] Split only for changed, non-directory files in a non-narrow layout [m2]
- [x] `s` and clicking `[s]` toggle unified ↔ split [m2]

## §8 Mouse
- [x] Tree: click selects; clicking a directory toggles it; wheel scrolls [m2]
- [x] Diff: wheel scrolls; Shift+wheel (and horizontal wheel) scrolls sideways [m2]
- [x] Buttons `◧`/`▤`, `▲`, `▼`, `[f]`, `[s]` are clickable [m2]
- [x] Dragging the `│` divider resizes the tree between 24 columns and 60% of the width; width persists in the state file [m2]

## §9 Keys (milestone 2)
- [x] `Alt+←` opens the tree if hidden (overlay in narrow layouts) [m2]
- [x] `f`, `s`, `n`/`N` (wrapping), `?` help overlay listing every binding [m2]
- [x] `]`/`[` and `▼`/`▲`: scroll so the next hunk starts at the top of the view [m2]
- [x] After the last hunk, go to the next changed file shown from the top (and backwards for `[`/`▲`) [m2]
- [x] Never page-scroll through a long file to reach the next change (300-line, 2-hunk e2e test) [m2]
- [x] With a directory selected, `]`/`[` move between changed files [m2]

## §12 State
- [x] `$XDG_STATE_HOME/quickdiff/state.toml` stores the tree width and the last filter and view [m2]

## §6.4 / §10 Live watching
- [x] Repo root watched recursively with notify; debounced at 80 ms (notify-debouncer-full) [m3]
- [x] `.git/` ignored except `HEAD`, `index`, `refs/**` (and `packed-refs`); a change there reloads HEAD and recomputes everything [m3]
- [x] Gitignored paths skipped [m3]
- [x] Per changed path: re-read, recompute status and diff, flash, expand ancestors, update counters, handle the buffer [m3]
- [x] Flash: row bg accent_800 for 1.6 s, then back to normal (cleared on `Tick`) [m3]
- [x] A change inside a collapsed directory expands its ancestors [m3]
- [x] New files appear with `A`; deleted tracked files get `D`; deleted untracked files disappear [m3]
- [x] New directories are picked up (a full rescan runs for directory events) [m3]
- [x] Clean buffer changed on disk: reloaded silently, cursor line/col kept (clamped) [m3]
- [x] Dirty buffer changed on disk: buffer kept and marked as a conflict (banner wired up in m4) [m3]
- [x] `w` pauses/resumes watching with only a toast (`watching paused` / `watching resumed`); resuming catches up [m3]
- [x] `--no-watch` disables the watcher [m3]
- [x] Toasts: dim, just left of the right group, for 2 s [m3]

## §7 Editor
- [x] Edit the working text in the diff view; context and `+` rows editable, `−` rows skipped [m4]
- [x] Enter edit mode by clicking code (cursor at clamped column), `e` (first visible editable line), or `Enter` [m4]
- [x] `Esc` leaves (edits kept); clicking outside the diff pane leaves [m4]
- [x] In edit mode single-letter keys type; `Alt+←` still switches panes [m4]
- [x] Bar cursor (DECSCUSR 6) in accent (OSC 12); current context line bg sel_dim [m4]
- [x] Live diff recomputed per input batch (well under 30 ms); counts and status follow [m4]
- [x] Movement keys, goal column, word moves, Shift-selection, mouse drag / double / triple click, Ctrl+A [m4]
- [x] Copy/cut/paste (OSC 52 + arboard + internal register), bracketed paste [m4]
- [x] Undo/redo (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y) grouped by typing run (500 ms pause or cursor move) [m4]
- [x] Enter keeps indentation; Tab/Shift+Tab indent/dedent line or selection with detected unit, per-language fallback [m4]
- [x] Backspace, Delete, Ctrl+Backspace [m4]
- [x] One buffer per opened file for the session; `●` in tree and title [m4]
- [x] Ctrl+S saves atomically (temp + rename), keeps permissions, line endings, trailing-newline state [m4]
- [x] Quit dialog `Unsaved changes in N files. [s]ave all  [d]iscard  [c]ancel` [m4]
- [x] Conflict banner `File changed on disk — [r]eload  [k]eep mine` for dirty buffers [m4]
- [x] Deleted, binary and >5 MB files can't be edited (toast with the reason) [m4]

## §11.1 LSP servers
- [x] Per-language config with built-in defaults (gopls, rust-analyzer, typescript-language-server, pyright, clangd); `enabled = false` turns one off [m5]
- [x] Lazy start on the first file of a language; one process per (language, workspace root); root markers [m5]
- [x] Initialize with rootUri, workspaceFolders, processId and the listed client capabilities [m5]
- [x] Offer `positionEncodings: ["utf-8","utf-16"]`; use the server's choice; conversion in `lsp/convert.rs` [m5]
- [x] didOpen on first use, incremental didChange with increasing versions (full sync if the server asks), didSave, didClose on quit [m5]
- [x] JSON-RPC framing written by hand; `$/cancelRequest` helper; server requests answered [m5]
- [x] Crash restart up to 3 times in 2 minutes, then `<cmd> stopped — LSP off for <lang>` [m5]
- [x] Missing binary: `<cmd> not found — LSP off for <lang>`, once per session [m5]
- [x] All LSP traffic logged at trace level [m5]
- [x] `--no-lsp` [m5]

## §11.2 Diagnostics
- [x] Underline each range: undercurl when supported, plain underline otherwise; underline color when supported, else foreground [m5]
- [x] Colors: error del, warning mod, info/hint accent_300 [m5]
- [x] `●` replaces the left space of the new line-number column, in the severity color [m5]
- [x] Message in a popup under the line while the cursor is on it (edit mode); Ctrl+K shows it in full [m5]
- [x] Bottom bar `✖ N` / `⚠ N` for the current file [m5]
- [x] Files with errors show their status letter in del (a `●` for clean files) [m5]

## §11.3 Completion
- [x] Triggered by identifier characters and server trigger characters (e.g. `.`), 50 ms after typing; in-flight requests cancelled with `$/cancelRequest` [m6]
- [x] Not triggered inside strings/comments (syntect scope at the cursor) unless opened with Ctrl+Space [m6]
- [x] Client-side case-insensitive subsequence filter on filterText/label; prefix matches first, then sortText, then label length [m6]
- [x] Re-filter locally while typing; re-request only when `isIncomplete` [m6]
- [x] Anchored at the word start, below the cursor; flipped above when there's no room; 34–64 wide, ≤ 8 rows, scrolls [m6]
- [x] Rows: icon (by kind, with colors) · label with matched chars in bold accent · detail only on the selected row (dim) · selected bg accent_900 [m6]
- [x] Docs panel after `completionItem/resolve` (100 ms after the selection settles): ≤ 40×12, right of the list or below it, markdown as text, code highlighted [m6]
- [x] ↑/↓ wrap, Enter/Tab accept, Esc closes, wheel scrolls, click accepts; closes when the cursor leaves the word [m6]
- [x] Accept: textEdit, else replace the word with insertText/label; additionalTextEdits; one undo step [m6]
- [x] Snippets: `$1`, `${1:placeholder}`, `${1|a,b|}`, `$0`; cursor at the first stop with the placeholder selected; Tab to the next stop [m6]

## §11.4 Hover
- [x] Ctrl+K in edit mode, or the mouse resting on code for 500 ms, opens a hover popup above the line (below if there's no room) [m7]
- [x] ≤ 60×15, scrollable with the wheel or ↑/↓ while focused (keyboard hover) [m7]
- [x] Markdown as plain text with fenced code highlighted [m7]
- [x] Esc or any edit closes it [m7]
- [x] Mouse resting on a diagnostic shows its message after 400 ms (§11.2) [m7]

## §11.5 Go to definition
- [x] F12 or Ctrl+click [m7]
- [x] One result: open the file (even unchanged), select and reveal it in the tree ignoring the filter; target line a third down; cursor at the target; edit mode [m7]
- [x] Several results: picker popup (`path:line`) with the completion keys [m7]
- [x] Results outside the repo open read-only [m7]
- [x] Jump stack: each jump pushes a position; Ctrl+O goes back [m7]

## §12 Config and CLI (milestone 8)
- [x] Every config key: diff_context, default_view, default_filter, line_numbers, tree_guides, tree_width, truecolor, indent, `[theme]` token overrides, `[lsp.*]` (with `enabled = false`) [m8]
- [x] A broken config falls back to defaults with a `config error` toast [m8]
- [x] Every CLI flag verified end to end, including `[PATH]` as a directory from elsewhere or a file to preselect [m8]
- [x] `--version`, `--help` exit 0; usage errors exit 1 [m8]
- [x] State (tree width, last filter and view) persists across restarts [m8]

## §6.1 / §13 Polish
- [x] 256-color fallback: nearest xterm-256 color for every token when truecolor is off [m8]
- [x] First frame < 150 ms on a 10k-file repo (measured 36 ms, release) [m8]
- [x] Diff recompute + re-render < 8 ms per keystroke on a 5,000-line file (measured ≈2.4 ms, release); `similar` runs with a deadline [m8]
- [x] Memory proportional to opened files (buffers and highlight caches only for files you open) [m8]
- [x] `cargo clippy -- -D warnings` and `cargo fmt --check` pass; CI on ubuntu-latest with Bun via `oven-sh/setup-bun` [m8]

## §16.8 Release
- [x] README: `cargo install --path .` (installs `qd`), a screenshot, key bindings [m8]
- [x] Release profile with `lto = true` [m8]
- [x] Static `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` binaries (`scripts/build-release.sh`, release workflow) [m8]

## Integrated terminal (added after v0.1.0)
- [x] Ctrl+J opens a shell panel at the bottom (open/focus/hide), shell keeps running while hidden
- [x] Colors, attributes, wide chars, cursor, scrollback (wheel), resize with the panel, drag-to-resize (persisted)
## Tree file operations (added after v0.1.0)
- [x] Right-click folders: New file, New folder, Rename, Delete; files: Rename, Delete; empty area: New file/folder at the root
- [x] `F2` rename, `Ctrl+N` new file, `Ctrl+Shift+N` new folder
- [x] Name prompt with validation; delete confirmation; buffers follow renames; empty folders shown

## Color themes (added after v0.1.0)
- [x] One Dark, Night Owl and GitHub Dark alongside the default
- [x] Ctrl+T picker with live preview, Enter keeps / Esc reverts, remembered across runs, `color_theme` config key

## File-tree icons (added after v0.3.1)
- [x] Folder icons (closed and open) and per-file-type icons (≈200 types), with an unknown-file icon
- [x] Ctrl+K icon-set picker: None (default), Symbols, Emoji; remembered; `icon_theme` config key

## Ctrl+hover link (added after v0.3.1)
- [x] Holding Ctrl over an identifier underlines it like a link before Ctrl+click go to definition
