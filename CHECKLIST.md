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
- [x] `Repository::discover` from the CLI path; not a repo → `quickdiff: not a git repository: <path>`, exit 1 [m1]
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
