# Quick Diff: build spec (v1, Rust)

> **For Claude Code:** this is the full spec for `quickdiff`, a small terminal tool for checking the git diff of a repo and making quick edits with language-server support. Build it in Rust, and **do the whole build in one run**: milestones 1 to 8 in order (section 16), without stopping to ask. Each milestone has to pass its verification gate (section 15) before you start the next one: unit, snapshot and **end-to-end tuistory tests** (section 14), plus a review of the implementation against this spec. Make **Conventional Commits** (`feat:`, `fix:`, `test:` …) at every stage. Where this spec is silent, choose the simplest thing that matches the design, write the decision into `DECISIONS.md`, and keep going.

## 0. Design reference

- **Interactive prototype:** https://claude.ai/artifact/AahUxkdbnYSJXAMzSkjGcr (page "Git Diff TUI").
  The link is private to its owner. If you (Claude Code) can't open it, ask the user for screenshots. You don't need it, though: every visual and behavioural detail is written out below, and this spec wins wherever the two disagree.
- The prototype is an HTML mock of a terminal, so its sizes are in pixels. Translate them into terminal cells as described here: 1 row is 1 line, and widths are in columns.

---

## 1. What it is

`quickdiff` opens in a git repo and shows, live:

1. a **file tree** of the repo, with changed files highlighted, and
2. a **diff view** of the selected file (working tree vs `HEAD`), where you can **edit the file directly**, with syntax highlighting and language-server features (completion, diagnostics, hover, go to definition).

Files are watched, so changes made by other tools (an editor, an AI agent, `git checkout`) appear immediately.

### Goals
- Opens fast (under 150 ms on a 10k-file repo) and stays responsive while files change underneath it.
- Answers "what changed?" in a glance, and lets you fix it without leaving the tool.
- Is keyboard-first and fully usable with the mouse.

### Non-goals (v1)
- Staging, committing, branches, history, blame, or comparing against any ref other than `HEAD`.
- Windows or macOS support. **The tool is Linux only.**
- Plugins and themes beyond the config overrides in section 12.
- Rename detection: a renamed file shows as a delete plus an add.

---

## 2. Decisions already made

| Topic | Decision |
|---|---|
| Platform | Linux only (x86_64 and aarch64). Truecolor terminals first, with a 256-color fallback. |
| Diff base | Working tree (including unsaved edits in open buffers) vs `HEAD`. Untracked, non-ignored files count as **added**. |
| Editing | A full multi-line editor inside the diff view: cursor anywhere, selections, undo/redo, clipboard. |
| Saving | **Explicit save** with `Ctrl+S`. The diff updates live from the in-memory buffer as you type. Unsaved buffers are marked, and quitting asks first. *(This is an assumption; see section 17.)* |
| LSP | Full v1: completion, diagnostics, hover and go to definition, using real servers (gopls, rust-analyzer, …) configured per language. |
| Name | Product name **Quick Diff**, binary `quickdiff`. The install docs suggest an optional `qd` alias. |

---

## 3. Tech stack

Use current stable versions of each crate, and commit `Cargo.lock`. MSRV is the latest stable Rust.

| Concern | Crate | Notes |
|---|---|---|
| TUI | `ratatui` + `crossterm` | Alternate screen, mouse capture, bracketed paste, cursor shape (bar in insert). |
| Async runtime | `tokio` (rt-multi-thread, process, io-util, sync, time, macros) | Used for the LSP processes, the watcher bridge and timers. |
| Git | `git2` with the `vendored-libgit2` feature | Repo discovery, HEAD blobs, status, index, ignore rules. |
| Line diff | `similar` | Myers diff with a deadline so huge files can't stall. |
| Text buffer | `ropey` | |
| Unicode | `unicode-width`, `unicode-segmentation` | Correct cursor columns for wide characters and grapheme clusters. |
| Syntax | `syntect` (default-fancy features) | Highlight state is cached per line and recomputed from the edited line down. Tree-sitter is a v2 option. |
| LSP types | `lsp-types` | Write the JSON-RPC framing (`Content-Length`) yourself over the child process's stdio. |
| JSON | `serde`, `serde_json` | |
| File watching | `notify` + `notify-debouncer-full` | Debounce at 80 ms. |
| Config | `serde` + `toml`, `directories` | Follows XDG paths. |
| CLI | `clap` (derive) | |
| Clipboard | OSC 52 first, `arboard` as the fallback | |
| Errors | `anyhow` (app), `thiserror` (modules) | |
| Logging | `tracing` + `tracing-subscriber` + `tracing-appender` | **Never log to stdout or stderr while the TUI is running.** Write to `$XDG_STATE_HOME/quickdiff/quickdiff.log`. |
| Tests | `insta` (snapshot tests of `ratatui::backend::TestBackend` output), `tempfile` | |

---

## 4. Architecture

A single-threaded **app state** is updated by **messages**, in an Elm-style loop. I/O runs on tokio tasks that send messages back to the loop.

```
src/
  main.rs            CLI parsing, terminal setup/teardown, panic hook (restores the terminal)
  app.rs             App state, Msg enum, update(), the main loop
  config.rs          config file loading, defaults
  keymap.rs          key → Action mapping per mode
  theme.rs           color tokens (section 6.1), truecolor/256 fallback
  git/
    repo.rs          discover, HEAD blob lookup, list files (tracked + untracked, not ignored)
    status.rs        per-file status A/M/D/clean vs HEAD
  diff/
    model.rs         DiffOp, Hunk, FileDiff {ops, hunks, add, del}
    compute.rs       similar-based line diff, hunk grouping with N context lines
    split.rs         pair −/+ runs into side-by-side rows
  editor/
    buffer.rs        Buffer {rope, path, head_text, dirty, version, line_ending, undo}
    cursor.rs        cursor + selection, movement by grapheme/word/line
    ops.rs           insert, delete, newline+indent, paste, indent/dedent
    undo.rs          grouped undo/redo transactions
  lsp/
    transport.rs     framing, request ids, cancellation
    client.rs        one server process: initialize, sync, requests
    registry.rs      language → server config, lazy start, restart policy
    convert.rs       position encoding (utf-8 / utf-16) ↔ rope offsets
  syntax.rs          syntect wrapper with per-line state cache
  watch.rs           notify → Msg::FsChanged(paths)
  ui/
    layout.rs        pane rects, narrow/tiny breakpoints
    tree.rs          file tree pane
    diff_view.rs     unified and split rendering, editor cursor and selection drawing
    statusbar.rs     bottom bar
    popup.rs         completion, hover, dialogs, toasts
```

**Messages:** `Key`, `Mouse`, `Paste`, `Resize`, `FsChanged`, `LspNotification`, `LspResponse`, `Tick` (every 250 ms, used only for timers like the flash and toasts), and `DebouncedDiff(path)`.

**Rendering:** redraw only after a message changes state. Draw only the visible rows: never build widgets for a whole 50k-line file.

---

## 5. Data model

```rust
enum Status { Added, Modified, Deleted, Clean }

struct Node { name, path, is_dir, children: Vec<NodeId>, parent: Option<NodeId>, changes: u32 /* dirs: count of changed descendants */ }

struct FileDiff {
    ops: Vec<DiffOp>,          // DiffOp { kind: Context|Add|Del, old_no: Option<u32>, new_no: Option<u32>, text_range }
    hunks: Vec<Hunk>,          // Hunk { old_start, old_len, new_start, new_len, section: String /* nearest func/type/impl line */, op_range }
    add: u32, del: u32,
}

struct Buffer { rope, path, head_text: Option<Arc<str>>, dirty: bool, version: i32 /* LSP */, line_ending: Lf|CrLf, undo: UndoTree, cursor, selection }
```

- The tree contains **every tracked file plus untracked, non-ignored files**. Deleted files stay in the tree, with status `D`.
- Sort children directories first, then alphabetically (case-insensitive).
- `changes` on each directory is the number of changed files below it.

---

## 6. Visual design

### 6.1 Color tokens (truecolor)

| Token | Hex | Used for |
|---|---|---|
| `bg` | `#161826` | Everything's background |
| `surface` | `#232532` | Popups (completion, hover, dialogs) |
| `text` | `#e9e9ed` | Default text |
| `dim` (neutral-500) | `#9397ab` | Secondary text, comments, inactive titles, sign of context lines |
| `lineno` (neutral-600) | `#75798c` | Line numbers |
| `border` (neutral-800) | `#3f424d` | Dividers, tree guides |
| `popup_border` (neutral-700) | `#595d6c` | Popup borders |
| `sel_dim` (neutral-900) | `#292b31` | Selected tree row when the tree is unfocused; current line in the editor |
| `accent` | `#9184d9` | Focused pane title, cursor, tree button when the tree is open |
| `accent_300` | `#d2cefd` | Directory names, branch name, hunk header text, function calls, field icons |
| `accent_400` | `#b5abfc` | Keywords, function/method icons |
| `accent_800` | `#423a6a` | Flash on a changed tree row |
| `accent_900` | `#2b2741` | Selected tree row (tree focused), hunk header background, selected completion row |
| `add` | `#82cb9b` | `+`, added status, `+N` counts |
| `del` | `#ed8b8b` | `−`, deleted status, `−N` counts, error diagnostics |
| `mod` | `#e2bf76` | Modified status, numbers, type icons, warnings |
| `str` | `#a6d0b3` | Strings, package icons |
| `add_bg` | `#182c1f` | Background of added lines |
| `del_bg` | `#381e1e` | Background of deleted lines |
| `empty_bg` | `#1f212b` | Filler cells in split view |
| `selection` | `accent` at 30% over the line background | Editor text selection |

256-color fallback: map each token to the nearest xterm-256 color, computed once at startup. Use truecolor only when `COLORTERM` is `truecolor` or `24bit`, or when the config forces it.

**Syntax colors** (map syntect scopes to these): `keyword`/`storage` → `accent_400`; `entity.name.function` and function calls → `accent_300`; `string` → `str`; `constant.numeric` → `mod`; `comment` → `dim`; everything else → `text`.

### 6.2 Layout (wide: 90 columns or more)

```
 Files  all [f]                        │ internal/tree/tree.go  modified        +12 −4  unified [s]
 ▾ cmd/                                │   1    1     package tree
 │ ▾ quickdiff/                         │   2    2
 │ │   main.go                       M │   3    3     // Tree holds the file hierarchy…
 ▾ internal/                        •6 │   4    4     type Tree struct {
 │ ▸ diff/                          •2 │   5    5         root  *Node
 │ ▾ tree/                          •2 │        6   +     cache []*Node
 │ │   node.go                         │        7   +     dirty bool
 │ │   tree.go                       M │   6    8     }
 │ │   tree_test.go                  A │ …
───────────────────────────────────────┴──────────────────────────────────────────────────────────
 ◧  ⎇ feat/tree-cache  3/13 changed  +84 −23                                               ▲  ▼
```

- **There are no boxes around the panes.** The Files pane and the diff pane sit side by side, separated by one `│` column in `border`. The bottom bar has a full-width `─` line above it in `border`, joined to the vertical divider with `┴`.
- **Files pane:** 34 columns wide (minimum 30). The user can resize it by dragging the divider; the width persists in the state file. Section 8 has the details.
- **Each pane has a 1-row title row at the top**, with 1 column of left padding:
  - Files: `Files` in bold, then `all [f]` or `changed only [f]` in `dim`. Clicking the label toggles the filter.
  - Diff: the path in bold, then the status word (`modified`, `added`, `deleted` or `unchanged`) in its status color. The right side, right-aligned, shows `+N` (add), `−N` (del), and `unified [s]` / `split [s]` in `dim` (only for changed files, and not when the layout is narrow). Clicking `[s]` toggles the view. When the buffer is dirty, add `●` in `mod` after the status word. In edit mode, the right side also shows `Ln 12, Col 5`.
  - **Focus:** the focused pane's title is in `accent`, and the unfocused one is in `dim`. Focus is shown only this way: no borders change.
- **Bottom bar** (1 row, 1 column of padding on each side):
  - On the left:
    - The files toggle: `◧` in `accent` when the tree is shown, `▤` in `text` when it's hidden. It's clickable.
    - `⎇ <branch>` in `accent_300`. A detached HEAD shows the short SHA. Hidden when the layout is narrow.
    - The changed counter: **`i/N changed` when the selected file is one of the changed files** (i is its 1-based position in changed-file order), **otherwise `N changed`**.
    - The repo totals: `+A` in `add` and `−D` in `del`.
  - On the right: diagnostics for the current file when there are any (`✖ 2` in `del`, `⚠ 1` in `mod`), then the `▲` and `▼` buttons (clickable; see section 9.3).
  - Transient toasts (section 10) appear just left of the right-side group for 2 s.
  - **Never show these in the bottom bar:** key hints, a mode badge (FILES/DIFF/EDIT), the file path, a watcher status label, or the last-changed file. The user deliberately removed all of them.
- **The terminal title** is set with OSC 2 to `quickdiff — <repo dir name>`.

### 6.3 Narrow (under 90 columns) and tiny (under 58 columns)

- **Narrow:**
  - The tree is hidden by default. When toggled on (`t` or the `▤` button), it **overlays** the diff from the left edge, at full height, as wide as the pane, with a `│` divider on its right.
  - Opening a file closes the overlay.
  - The branch name is hidden, and split view is unavailable (the unified view is forced).
  - Tree rows stay 1 row high. (The prototype's taller rows were only for touch.)
- **Tiny:** the diff title shows only the file name, not the full path, and the old line-number column is hidden.

### 6.4 File tree rows

`<guides><arrow><name>` on the left and the status on the right:

- **Guides:** `│ ` repeated per depth level, in `border`. Use 2 spaces per level instead if `tree_guides = false`.
- **Arrow:** `▾ ` (open) or `▸ ` (closed) for directories, in `dim`; 2 spaces for files.
- **Name:** directories are `name/` in `accent_300`. Files are colored by status: M is `mod`, A is `add`, D is `del`, and clean files are `text`.
- **Right column:** files show `M`, `A` or `D` in the status color, plus `●` in `mod` if the buffer has unsaved edits. Directories show `•N` in `dim` when N > 0.
- **Selected row background:** `accent_900` when the tree is focused, `sel_dim` when it isn't.
- **Flash:** when a file changes on disk, its row background is `accent_800` for 1.6 s, then returns to normal. A terminal can't fade, so just switch it back.
- **Expanded by default:** every directory that contains changes. When a watched change touches a file inside a collapsed directory, expand its ancestors.
- **Filter `f`:** `all` shows every file; `changed only` hides files and directories with no changes. Switching to "changed only" while an unchanged file is selected selects the first changed file.

### 6.5 Diff view: unified

Each row has these columns: `[old no: 5, right-aligned, lineno][new no: 5, right-aligned, lineno][1 space][sign: 3, centered][code]`.

- **Sign:** `+` in `add`, `−` (U+2212) in `del`, or a space for context lines.
- **Backgrounds:** added rows are `add_bg` and deleted rows are `del_bg`, across the full row width, including the number columns.
- **Code** is syntax-highlighted over the row background.
- **Long lines:** don't wrap them. The pane scrolls horizontally (`Shift+wheel`, or `←`/`→` in read mode when the cursor isn't in the editor).
- **Context mode** (config `diff_context`):
  - `full` (default): the whole file is shown, with no hunk headers.
  - `hunks`: only the changes, with 3 lines of context, grouped into hunks. Each hunk starts with a header row: `@@ -a,b +c,d @@ <section>`, in `accent_300` on `accent_900`. The section is the nearest preceding line that starts a function, type or impl, trimmed. Put 1 blank row between hunks.
- **Unchanged files** show the whole file, with no signs and no backgrounds.
- **Deleted files:** the whole old content in `del` style. They're read-only.
- **Binary files:** a centered `dim` message, `binary file changed (N KB → M KB)`. They're read-only.
- **Directory selected:** instead of a diff, show a `dim` line (`changed under this folder`, or `nothing changed under this folder`), then one row per changed file below it: `<status letter>  <relative path>  +N  −N`, with the counts right-aligned in 5-column fields. Rows are clickable, and `Enter` opens them.
- **Clean repo with nothing selected:** a centered `dim` message, `working tree clean`.

### 6.6 Diff view: split

- There are two equal halves with a `│` divider in `border`. The left half is the old side (number, sign, code) and the right half is the new side.
- Runs of `−` lines are paired row by row with the `+` lines that follow them. The shorter side is padded with `empty_bg` filler cells.
- Context lines appear on both sides.
- Split view is only available for changed, non-directory files, and only when the layout isn't narrow.
- **Editing happens only on the right side.**

### 6.7 Popups

All popups use the `surface` background and a rounded border (`╭╮╰╯`) in `popup_border`, with 1 column of inner padding. They're drawn on top of everything else.

---

## 7. Editor

Editing happens directly in the diff view, on the **new / working-tree text**. The rows you can edit are the context (unchanged) and `+` rows. `−` rows are visual only: the cursor skips over them, and you can't place it there.

### 7.1 Entering and leaving
- **Enter edit mode** in any of these ways:
  - click on a code cell: the cursor goes to that column, clamped to the line length;
  - press `e`: the cursor goes to the start of the first editable line visible at the top;
  - press `Enter` on an editable line while the diff pane is focused.
- **Leave** with `Esc`. Unsaved edits stay in the buffer. Clicking outside the diff pane also leaves edit mode.
- **While editing:**
  - Global single-letter keys (`t`, `f`, `s`, `w`, `n`, `e`, `q`, …) type text instead of running commands.
  - `Alt+←` and `Alt+→` still switch panes.
  - The terminal cursor is shown as a bar (DECSCUSR 6) in `accent`.
  - The current line's background is `sel_dim` if it's a context line. Added lines keep `add_bg`.
- **The diff updates live:** recompute it ≤ 30 ms after the last keystroke (debounced). Newly typed lines turn green, and removed lines appear in red at their old position.

### 7.2 Keys in edit mode (VS Code-style)

| Keys | Action |
|---|---|
| Arrows, `Home`/`End`, `PgUp`/`PgDn`, `Ctrl+Home`/`Ctrl+End` | Move. Up/down keeps the goal column and skips `−` rows. |
| `Ctrl+←` / `Ctrl+→` | Word left / right |
| `Shift` + any movement | Extend the selection |
| Mouse drag, double-click (word), triple-click (line) | Select |
| `Ctrl+A` | Select all |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut / paste. Bracketed paste is supported. |
| `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y` | Undo / redo. Undo groups by typing run, so a pause of 500 ms or a cursor move starts a new group. |
| `Enter` | New line, keeping the current line's indentation |
| `Tab` / `Shift+Tab` | Indent / dedent the line or selection. The indent unit is detected from the file (tabs vs N spaces). The fallback is per language: Go uses tabs, everything else 4 spaces (config `indent`). |
| `Backspace`, `Delete`, `Ctrl+Backspace` (delete a word) | Delete |
| `Ctrl+S` | Save |
| `Ctrl+Space` | Open completion |
| `Ctrl+K` | Hover at the cursor |
| `F12`, or `Ctrl+click` | Go to definition |
| `Ctrl+O` | Jump back after go to definition |
| `Esc` | Close the popup if one is open, otherwise leave edit mode |

When the completion popup is open, `↑`/`↓`, `Enter`, `Tab` and `Esc` belong to the popup (section 11.3).

### 7.3 Buffers and saving
- **One buffer per opened file**, kept for the whole session. Switching files keeps unsaved edits; the file shows `●` in the tree and the title.
- **Save** (`Ctrl+S`):
  - Write atomically: write a temp file in the same directory, then rename it over the original.
  - Preserve the file's permissions, its line endings (LF or CRLF, detected on load) and whether it ends with a newline.
  - After saving, clear the dirty flag and send `didSave` to the language server.
- **Quitting with dirty buffers:** show a dialog, `Unsaved changes in N files. [s]ave all  [d]iscard  [c]ancel`.
- **The file changes on disk while its buffer is dirty:** don't overwrite the user's edits. Show a 1-row banner at the top of the diff pane in `mod`: `File changed on disk — [r]eload  [k]eep mine`.
- **The file changes on disk while its buffer is clean:** reload silently and keep the cursor's line and column, clamped.
- **Files you can't edit:** deleted files, binary files, and files over 5 MB. Trying to edit one shows a toast explaining why.

---

## 8. Mouse

Enable mouse capture.

- **Tree:** click a row to select it, and click a directory to toggle it open or closed. The wheel scrolls.
- **Diff:** the wheel scrolls (`Shift+wheel` scrolls horizontally). Click to edit (section 7.1); drag to select.
- **Buttons:** `◧`/`▤`, `▲`, `▼`, `[f]` and `[s]` are clickable.
- **Divider:** dragging the `│` divider resizes the tree, between 24 columns and 60% of the width.
- **Completion popup:** clicking an item accepts it.

---

## 9. Keys outside edit mode

### 9.1 Global
| Key | Action |
|---|---|
| `Tab` | Toggle focus between Files and diff (when the tree is visible) |
| `Alt+←` / `Alt+→` | Focus Files / diff. Focusing Files opens the tree if it's hidden. |
| `t` | Show or hide the Files pane |
| `f` | Filter: all ↔ changed only |
| `s` | Unified ↔ split |
| `w` | Pause or resume file watching. There's no permanent indicator, just a toast: `watching paused` / `watching resumed`. |
| `n` / `N` | Next / previous changed file (wraps around) |
| `?` | Help overlay listing every key binding. This replaces the removed hint bar. |
| `q`, `Ctrl+C` | Quit (with the unsaved-changes dialog if any buffer is dirty) |

### 9.2 Files pane focused
`↑`/`↓` or `k`/`j` move; `Home`/`End` jump. `→`, `Enter` or `Space` opens a directory (if it's already open, `→` moves into it) or opens a file (focusing the diff in narrow layouts). `←` collapses a directory, or goes to the parent.

**Selecting a file shows its diff immediately.** The tree keeps focus until the file is opened.

### 9.3 Diff pane focused (read mode)
- `↑`/`↓` or `k`/`j` scroll 1 line; `PgUp`/`PgDn`/`Space` scroll 80% of the height; `Home`/`End` go to the top or bottom.
- `]` / `[` and the `▼` / `▲` buttons go to the **next / previous change**:
  - Scroll so the next hunk starts at the top of the view.
  - After the last hunk in a file, go to the next changed file and show it from the top (and backwards for `[`/`▲`).
  - **Never page-scroll through a long file to reach the next change.** The user explicitly asked for this.
  - When a directory is selected, these move between changed files.
- `e` enters edit mode (section 7.1).

---

## 10. Git and watching

- **Opening a repo:** call `Repository::discover` from the CLI path (default: the current directory).
  - If it isn't a repo, print `quickdiff: not a git repository: <path>` and exit with code 1.
  - In an empty repo with no HEAD, every file counts as added.
- **Status:**
  - For each file, compare the working-tree content (the buffer, if one is open) with the `HEAD` tree blob at that path.
  - Use `git2` status to find candidates quickly, with untracked files included, ignored files excluded, and submodules shown as a single row that can't be opened.
  - Compute `add`/`del` with `similar`, and cache the result per (path, content hash).
- **Branch:** the shorthand name of HEAD, or the 7-character SHA when HEAD is detached.
- **Watcher:**
  - Watch the repo root recursively, ignoring `.git/` except `.git/HEAD`, `.git/index` and `.git/refs/**`. A change to any of those means HEAD moved: reload HEAD and recompute everything.
  - Skip paths that `.gitignore` excludes.
  - Debounce changes at 80 ms. For each changed path:
    - re-read the file;
    - recompute its status and diff;
    - flash its row (section 6.4) and expand its ancestors;
    - update the counters;
    - handle the buffer as described in section 7.3.
  - New files appear in the tree, and deleted ones get status `D`, or disappear if they were untracked.
- **Toasts:** short `dim` messages in the bottom bar for 2 s. Use them for watcher pause/resume, LSP problems, save errors and "can't edit" reasons.

---

## 11. LSP

### 11.1 Servers
Servers are configured per language in `config.toml`. These are the built-in defaults; a server is skipped silently if its binary isn't on `PATH`:

```toml
[lsp.go]      command = "gopls"
[lsp.rust]    command = "rust-analyzer"
[lsp.typescript] command = "typescript-language-server"  args = ["--stdio"]  filetypes = ["ts","tsx","js","jsx"]
[lsp.python]  command = "pyright-langserver"  args = ["--stdio"]
[lsp.c]       command = "clangd"  filetypes = ["c","h","cpp","hpp","cc"]
```

- **Startup:** start a server lazily, the first time a file of its language is opened. Run one process per (language, workspace root). The workspace root is the repo root, or the nearest directory containing a root marker (`go.mod`, `Cargo.toml`, `package.json`, `pyproject.toml`, `compile_commands.json`).
- **Initialize:**
  - Send `rootUri`, `workspaceFolders` and `processId`.
  - Client capabilities:
    - completion, with snippet support, resolve support (`documentation`, `detail`, `additionalTextEdits`) and `MarkupKind` markdown/plaintext;
    - hover with markdown;
    - definition;
    - `publishDiagnostics`;
    - incremental text sync.
  - Offer `positionEncodings: ["utf-8","utf-16"]` and use whichever the server picks, converting positions in `lsp/convert.rs`.
- **Sync:** send `didOpen` when a buffer is first created, incremental `didChange` on every edit (with a version that keeps increasing), `didSave` on save and `didClose` on quit.
- **Failures:**
  - If a server crashes, restart it automatically up to 3 times in 2 minutes, then give up and show a toast: `gopls stopped — LSP off for go`.
  - If the binary is missing, show a toast once per session: `gopls not found — LSP off for go`.
- **Logging:** log all LSP traffic at `trace` level to the log file.

### 11.2 Diagnostics
- **Inline:** underline each diagnostic's range, using undercurl (`CSI 4:3 m`) when the terminal supports it and a plain underline otherwise. Use the underline color (`CSI 58`) when supported, and the foreground color otherwise. Colors: error is `del`, warning is `mod`, info and hint are `accent_300`.
- **Number column marker:** replace the left space of the new line-number column with `●` in the severity color.
- **Message:** while the cursor is on a diagnostic in edit mode (or the mouse hovers it for 400 ms), show the message in a 1-line popup under the line, truncated, with `Ctrl+K` showing it in full.
- **Bottom bar:** show error and warning counts for the current file (section 6.2).
- **Tree:** files with errors put their status letter in `del`. Changed and clean files are both affected.

### 11.3 Completion popup
This matches the prototype's popup exactly.

- **Trigger:**
  - Typing an identifier character, or one of the server's `triggerCharacters` (for example `.`).
  - `Ctrl+Space` opens it manually.
  - Don't trigger inside strings or comments (use the syntect scope at the cursor), unless it was opened manually.
  - Wait 50 ms after typing before sending the request. Cancel any request already in flight with `$/cancelRequest`.
- **Filtering and sorting:**
  - Filter on the client against the word before the cursor, using `filterText` when the item has one, otherwise `label`. Match case-insensitively by subsequence.
  - Rank prefix matches first, then by the server's `sortText`, then by label length.
  - Re-filter locally as the user keeps typing, and re-request only when `isIncomplete` is set.
- **Placement:**
  - Anchor the popup at the start of the word, on the row **below** the cursor.
  - Flip it **above** the line when there isn't room below.
  - It's 34–64 columns wide, with at most 8 visible rows; it scrolls when there are more items.
- **Each row:** `[icon, 2 columns][label][detail, right-aligned]`.
  - The characters that matched the typed text are in `accent`, bold.
  - Only the **selected** row shows its detail (the signature or type, in `dim`, truncated). The selected row's background is `accent_900`.
- **Icons by `CompletionItemKind`:**

  | Kinds | Icon | Color |
  |---|---|---|
  | Function, Method, Constructor | `ƒ` | `accent_400` |
  | Field, Property | `◇` | `accent_300` |
  | Variable | `x` | `accent_300` |
  | Class, Struct, Interface, Enum, TypeParameter | `◈` | `mod` |
  | Constant, EnumMember | `π` | `accent_300` |
  | Keyword | `≡` | `dim` |
  | Module | `{}` | `str` |
  | Text | `ab` | `dim` |
  | Snippet | `▭` | `text` |
  | Anything else | `•` | `dim` |

- **Docs panel:**
  - When the selected item has `documentation` (after `completionItem/resolve`, sent 100 ms after the selection settles), show a second popup to the right of the list: up to 40 columns × 12 rows, markdown rendered as plain text, with code blocks syntax-highlighted.
  - If there isn't room on the right, put it below the list.
- **Keys:** `↑`/`↓` select (wrapping around); `Enter` or `Tab` accept; `Esc` closes; the mouse wheel scrolls; a click accepts.
  - The popup closes when the cursor leaves the word or the buffer changes elsewhere.
- **Accepting an item:**
  - Apply `textEdit` if the item has one, otherwise replace the typed word with `insertText` or `label`. Then apply any `additionalTextEdits` (auto-imports).
  - **Snippets:** expand `$1`… / `${1:placeholder}` / `$0`. In v1, insert the placeholder text and put the cursor at the first tab stop, selecting the placeholder if there is one. `Tab` jumps to the next tab stop until `$0` is reached.
  - The insertion is a single undo step.

### 11.4 Hover
`Ctrl+K` in edit mode, or the mouse resting on an identifier for 500 ms, opens a hover popup above the line (or below it if there's no room):

- At most 60 × 15 cells, scrollable with the wheel or `↑`/`↓` while it's focused.
- Markdown rendered as plain text, with fenced code highlighted.
- `Esc` or any edit closes it.

### 11.5 Go to definition
`F12` or `Ctrl+click`:

- **A single result** opens that file in the diff view, even if it's unchanged; in that case the tree selects it and reveals it, ignoring the filter. The target line is placed one third of the way down the view, the cursor goes to the target position, and edit mode is entered.
- **Several results** open a small picker popup (`path:line` for each), using the same keys as completion.
- **Results outside the repo** (for example in the Go module cache) open read-only.
- **The jump stack:** each jump pushes a position onto it, and `Ctrl+O` goes back.

---

## 12. Config and CLI

`$XDG_CONFIG_HOME/quickdiff/config.toml`. Every key is optional, and these are the defaults:

```toml
diff_context   = "full"      # "full" | "hunks"
default_view   = "unified"   # "unified" | "split"
default_filter = "all"       # "all" | "changed"
line_numbers   = true
tree_guides    = true
tree_width     = 34
truecolor      = "auto"      # "auto" | "always" | "never"
indent         = { default = "4 spaces", go = "tab", makefile = "tab" }

[theme]                      # optional overrides of any token in 6.1, e.g.
# accent = "#9184d9"

[lsp.go]                     # see 11.1; set enabled = false to turn one off
```

State, such as the tree width and the last filter and view, is saved to `$XDG_STATE_HOME/quickdiff/state.toml`.

**CLI:**

```
quickdiff [PATH]            # repo dir, or a file inside a repo (opens with that file selected)
  --split | --unified
  --hunks | --full
  --changed                 # start with the "changed only" filter
  --no-watch
  --no-lsp
  --log-level <level>       # default: info
  -V, --version / -h, --help
```

Exit codes: 0 for success, 1 for a usage error or not being in a repo, 2 for an internal error. Any internal error is printed after the terminal is restored.

---

## 13. Quality bar

- **Speed:**
  - The first frame appears in under 150 ms on a 10k-file repo; status runs in the background if needed.
  - Diff recompute plus re-render takes under 8 ms per keystroke on a 5,000-line file. Pass a deadline to `similar` so it falls back to a cruder diff instead of stalling.
  - Memory stays proportional to the files you open, not to the size of the repo.
- **Terminal safety:**
  - A panic hook and a Ctrl+C handler always restore the terminal: leave the alternate screen, show the cursor, disable raw mode and turn mouse capture off.
  - `SIGTSTP` (`Ctrl+Z` outside edit mode) suspends and resumes cleanly.
- **Unicode:**
  - Cursor movement works per grapheme, and display columns use `unicode-width`.
  - Tabs render as `tab_width` spaces (default 4), and the cursor never lands in the middle of a tab.
- **Tests:**
  - **Unit tests:** diff and hunk grouping (including the hunk header's section detection), split pairing, editor ops and undo grouping, LSP framing and position-encoding conversion, and the `i/N changed` counter.
  - **Snapshot tests** (`insta` with `TestBackend`) at 120×40 and 70×30, covering:
    - a modified file (unified, full);
    - hunks mode;
    - split view;
    - a directory selected;
    - the tree filter set to changed only;
    - the narrow tree overlay;
    - the completion popup, below and flipped;
    - a dirty buffer;
    - the conflict banner.
  - **Integration tests:** a temp git repo built with `git2`, with files modified, added and deleted on disk to check that status, counts and flashes update.
  - **End-to-end tests:** with tuistory, as described in section 14.
  - `cargo clippy -- -D warnings` and `cargo fmt --check` pass in CI (GitHub Actions on ubuntu-latest).

---

## 14. End-to-end tests with tuistory

[tuistory](https://www.npmjs.com/package/tuistory) is a Playwright-style library for TUIs. It runs the **real `quickdiff` binary** in a virtual terminal, sends keys, and waits for text on screen. Use it as the end-to-end layer, on top of the Rust unit and snapshot tests.

### 14.1 Setup
- **Layout:** an `e2e/` folder at the repo root, written in TypeScript and run with **Bun** (`bun test`, using `bun:test`). Put an exact tuistory version in `e2e/package.json` (whatever is current when you set it up), and commit `bun.lock`.
- **API:** check the API against tuistory's README for that version. The core is:
  - `launchTerminal({ command, args, cols, rows, cwd, env })` starts the program;
  - `session.waitForText(textOrRegex, { timeout })` waits for something on screen;
  - `session.press(['ctrl','s'])` sends keys, and `session.type('text')` types text;
  - `session.click(textOrRegex)` clicks on screen text;
  - `session.text()` returns the screen, with optional style filters;
  - `session.close()` ends the session. Call it in `finally` or `afterEach`, so nothing is left running.
- **Waiting:** never use `sleep`. Always wait for text with a timeout: 5 s for startup, 2 s for anything after that.
- **Helpers** (`e2e/helpers.ts`):
  - `makeRepo(spec)` creates a temp git repo. It writes the files, commits them as HEAD, then applies working-tree changes (modify, add, delete). The default fixture mirrors the prototype's sample project: `cmd/quickdiff/main.go`, `internal/tree/tree.go`, `internal/tree/tree_test.go` (added), `internal/diff/parser.go`, `internal/diff/hunk.go` (added), `internal/git/status.go`, `internal/git/watch.go` (added), `internal/ui/model.go`, `internal/ui/keys.go`, `internal/ui/help.go` (deleted), `go.mod`, `README.md`, `Makefile` and `.gitignore`.
  - `launch(repo, opts)` runs `../target/debug/quickdiff` with `cols: 120, rows: 40` by default. Set the env vars `TERM=xterm-256color` and `COLORTERM=truecolor`, plus `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `HOME` pointing at temp directories, so the user's own config never leaks in. Pass `--no-lsp` unless the test is about LSP.
  - `screen(session)` returns `session.text()`, trimmed, for assertions and for printing when a test fails.
- **Fake language server:** `e2e/fake-lsp.ts` is a tiny LSP server run with Bun, used so the LSP tests are deterministic.
  - It answers `initialize` with completion (trigger characters `.`), hover and definition support.
  - For `textDocument/completion` it returns a fixed list: `Println` (Function, detail `func(a ...any) (n int, err error)`), `Printf`, `Sprintf` and `Errorf`.
  - For hover it returns markdown, and for definition it returns a location in another fixture file.
  - After each `didChange`, it publishes 1 error diagnostic on any line containing `BROKEN`.
  - Tests point at it through a temp `config.toml` (`[lsp.go] command = "bun", args = ["fake-lsp.ts"]`).
- **Real servers:** a `real-lsp.test.ts` smoke test uses real `gopls` and is **skipped when `gopls` isn't on `PATH`**.
- **Running:** `cargo build && (cd e2e && bun install && bun test)`. Add it to CI as well, installing Bun with `oven-sh/setup-bun`.

### 14.2 Scenarios (each test file covers one milestone, and every file runs at every gate)

| File | What it checks (non-exhaustive: add a test for every key and behaviour in sections 6–11) |
|---|---|
| `m1-layout.test.ts` | **Startup:** in the fixture repo, the screen shows `Files  all [f]`, the tree with `main.go M`, `tree_test.go A` and `help.go D`, and the bottom bar with `⎇ main` and `changed` totals. **Content:** selecting `tree.go` shows `modified` and `+N −N` in the title, and its line numbers. **Not a repo:** running outside a repo prints the error and exits with 1. **Removed items stay removed:** none of `FILES`, `DIFF`, `EDIT`, `watching` or the selected path appears in the bottom bar. |
| `m2-navigation.test.ts` | **Changed files:** `n`/`N` move through them, and the bottom bar shows `1/7 changed` → `2/7 changed`. An unchanged file shows `7 changed`. **Views:** `s` switches to split; `--hunks` shows `@@` headers. **Next change:** `]` and the `▼` button go to the next hunk, then the next file, and never page-scroll a long file. Test this with a 300-line fixture that has 2 hunks. **Filter:** `f` toggles `changed only` and hides clean files. **Folders:** selecting a directory lists its changed files, and `Enter` opens one. **Narrow:** at `cols: 70` the tree is hidden and `t` opens it as an overlay. **Help:** `?` shows the help overlay. **Mouse:** clicking a tree row selects it. |
| `m3-watch.test.ts` | **Changes on disk:** appending a line to a clean file makes it appear as `M` and updates the counts. Creating a new file adds it with `A`. Deleting a file makes it `D`. **HEAD:** `git commit -am` from the test makes those files clean again. **Pausing:** `w` shows `watching paused`, after which changes aren't picked up until `w` is pressed again. |
| `m4-editor.test.ts` | **Typing:** `e`, then typing `// hello`, shows the new line with `+` and the title shows `●`. **Saving:** `ctrl+s` saves, and the file on disk (read from the test) contains the text with its original line endings. **Undo and redo:** `ctrl+z` removes the edit, and `ctrl+y` restores it. **Quitting:** quitting with unsaved changes shows the dialog, and `c` cancels. **Conflicts:** an external write to a dirty file shows the `File changed on disk` banner; `k` keeps the user's edits. **Read-only:** a deleted file refuses editing and shows a toast. **Indentation:** `Enter` keeps the indentation. |
| `m5-lsp.test.ts` | **Diagnostics** (using the fake server): typing `BROKEN` produces `✖ 1` in the bottom bar and the `●` marker. Removing it clears both. **Missing server:** a server that isn't installed shows the `not found` toast once. |
| `m6-completion.test.ts` | **The popup:** typing `fmt.` opens it with `Println` first and its detail `func(a ...any)` showing. **Navigation:** `down` selects `Printf`. **Accepting:** `enter` inserts `Printf()` with the cursor inside the parentheses. **Closing:** `esc` closes it. **Manual open:** `ctrl+space` opens it. **Placement:** near the bottom of the screen, the popup appears above the line. |
| `m7-hover-def.test.ts` | **Hover:** `ctrl+k` shows the hover text. **Go to definition:** `F12` opens the other file and selects it in the tree, and `ctrl+o` goes back. |
| `m8-cli-config.test.ts` | **Flags:** `--split`, `--hunks`, `--changed`, `--no-watch` and `[PATH]` each take effect, and a file path preselects that file. **Config:** a `config.toml` setting `default_view = "split"` takes effect. **State:** the tree width persists across restarts. **Version:** `--version` prints the version. |

**Colors:** where they matter, assert them with `session.text({ foreground: … })` style filters, for example that added signs are green and the focused title uses the accent. If the filters can't express a check, cover it with a Rust snapshot test instead.

---

## 15. How to work: verification gates and commits

### 15.1 One run, gated stages
Build milestones 1 → 8 back to back. **For each milestone:**

1. **Implement** the milestone.
2. **Write** its unit and snapshot tests, and its tuistory file from section 14.2.
3. **Run the gate.** All of these must pass:
   - `cargo fmt --check`
   - `cargo clippy --all-targets -- -D warnings`
   - `cargo test`
   - `cargo build && (cd e2e && bun test)`: the **whole** e2e suite, not just the new file, so earlier milestones are checked for regressions.
4. **Check the implementation:**
   - Re-read the sections of this spec that the milestone covers, and tick every requirement in `CHECKLIST.md` (one line per requirement, organized by section).
   - Launch the app with the tuistory CLI on the fixture repo at 120×40 and 70×30, and compare the screen with the layout and rules in section 6. Run `tuistory launch "<cmd>" -s qd --cols 120 --rows 40`, then `tuistory -s qd snapshot --trim`, then `tuistory -s qd close`.
   - Fix anything that differs, then run the gate again.
5. **Commit** (section 15.2), and only when the gate is green.
6. **Go straight to the next milestone.**

- **Don't stop to ask questions.** When something is unclear, use the defaults in section 17, record the choice in `DECISIONS.md`, and continue.
- **Stop only if** a gate can't be made green after a real effort. In that case, commit the work so far on a branch and write up exactly what fails and why.
- **When milestone 8 is done:**
  - Run the full gate one last time.
  - Write `REPORT.md`, covering what was built, the test counts per layer, any deviations from the spec, known issues, and how to run it.
  - Tag `v0.1.0`.

### 15.2 Commits (Conventional Commits)
- **Start:** set up the repo with `git init -b main`. The first commit is `chore: scaffold cargo project and e2e harness`.
- **Format:** `type(scope): subject`. The subject is imperative and at most 72 characters. Add a body when the reason isn't obvious from the subject.
- **Types:**
  - `feat` for new behaviour
  - `fix` for bugs, including bugs found by a gate
  - `test` for tests on their own
  - `refactor`
  - `perf`
  - `docs`
  - `style`
  - `build`
  - `ci`
  - `chore`
- **Scopes:** `tree`, `diff`, `split`, `statusbar`, `git`, `watch`, `editor`, `lsp`, `completion`, `hover`, `config`, `cli`, `theme`, `e2e`.
- **How many:** make several small commits per milestone, one per coherent change. Examples:
  - `feat(tree): render file tree with status colors and guides`
  - `feat(statusbar): show i/N changed counter`
  - `test(e2e): cover next-change navigation across files`
  - `fix(diff): keep ▼ from page-scrolling long files`
- **Ending a milestone:** close each one with the gate green and a commit like `chore: complete milestone 2 (navigation and views)`, and tag it `m2`.
- **Rules:** never commit failing tests, never use `--no-verify`, and never rewrite history that's already committed.

---

## 16. Milestones (build in this order)

1. **Skeleton and read-only diff.**
   - CLI, terminal setup and teardown, theme tokens, repo discovery, file tree (`all` filter), unified full-file diff with line numbers, signs, backgrounds and syntax colors, bottom bar (toggle, branch, counter, totals), title rows, and focus colors.
   - *Done when:* running `quickdiff` in a repo looks like the layout in section 6.2.
2. **Navigation and views.**
   - Hunks mode, split view, the directory view, the filter, `n`/`N`, `[`/`]` and `▲`/`▼` behaving as in section 9.3, the narrow and tiny layouts, mouse support (except the editor), the divider drag, the help overlay, and the state file.
3. **Live watching.**
   - The watcher, debounce, flash, expanding ancestors, HEAD changes, `w` with toasts, and new and deleted files.
4. **Editor.**
   - Buffers, cursor, selection, undo/redo, clipboard, indentation, the live diff while typing, save, the quit dialog, the conflict banner, and the "can't edit" cases.
5. **LSP core.**
   - The registry, spawning, initialize, sync, the restart policy, toasts, and diagnostics (underline, marker, message, counts).
6. **Completion.**
   - Everything in section 11.3, including the docs panel and snippets.
7. **Hover and go to definition**, with the jump stack.
8. **Polish and release.**
   - Config overrides, every CLI flag, the 256-color fallback, performance checks, and the README (install with `cargo install --path .`, the `qd` alias, a screenshot, and the key bindings).
   - A release build with `lto = true`, plus static `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` binaries.

After each milestone, run its verification gate (section 15.1). Update snapshots only on purpose, and list anything that differs from this spec in `DECISIONS.md`.

---

## 17. Assumptions to confirm with the user

These were chosen as defaults. Ask the user before changing them, or ask whenever one turns out to be wrong:

1. **Saving** is explicit (`Ctrl+S`), with a quit prompt. The alternative is auto-saving on every edit, as in the prototype.
2. **The `?` help overlay** replaces the removed key-hint bar.
3. **Diagnostic counts** appear in the bottom bar. The user removed other items from it, so check that they want these.
4. **Default LSP servers:** gopls, rust-analyzer, typescript-language-server, pyright and clangd.
5. **Files over 5 MB** are read-only.
6. **The license** is MIT. It hasn't been chosen yet.