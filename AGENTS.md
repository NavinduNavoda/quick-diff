# Working on this repo

Quick Diff (`qd`) is a Rust terminal app: a live file tree, a diff of the selected file against `HEAD` that you can edit in place, language-server support, an integrated terminal and color themes. Linux only.

## Where things are

- `docs/spec/main-spec.md` is the original spec. `DECISIONS.md` records every choice made where the spec is silent, and every deviation from it. `CHECKLIST.md` tracks the requirements.
- `src/app.rs` holds the app state, the `Msg` enum and `update()`. All I/O (git scans, the watcher, language servers, the terminal) runs elsewhere and sends messages back. Features live in their own modules: `nav.rs`, `edit.rs`, `live.rs`, `lsp_app.rs`, `completion.rs`, `hover.rs`, `fileops.rs`, `term_app.rs`, `theme_picker.rs`.
- `src/ui/` draws everything, cell by cell, for visible rows only.
- `src/tests.rs` holds the app-level and snapshot tests (temp repos built with git2, rendered through `TestBackend`). Unit tests sit next to the code they test.
- `e2e/` holds the tuistory end-to-end tests, which drive the real binary. `e2e/fake-lsp.ts` is the language server they use.

## Rules

- Draw text only through `ui::put` and `ui::put_trunc`. They turn control characters into visible symbols, so file contents and names can never send escape sequences to the terminal.
- Never print to stdout or stderr while the TUI runs. Log with `tracing`; it goes to `$XDG_STATE_HOME/quickdiff/quickdiff.log`.
- Every change comes with tests: a Rust test for the logic, and a tuistory test when it changes what a user sees or presses. Update `insta` snapshots only on purpose.
- Record any new choice the spec doesn't cover in `DECISIONS.md`, and add new key bindings to the help overlay (`src/ui/popup.rs`) and the README.

## Checks

All of these must pass before a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build && (cd e2e && bun install && bun test)
```

Performance budgets: `cargo test --release -- --ignored perf --nocapture`.

## Writing and git

- Write prose plainly: short sentences, no filler.
- `main` is protected: every change goes through a pull request.
- Commits follow Conventional Commits, `type(scope): subject`, with the subject imperative and at most 72 characters. Scopes: `tree`, `diff`, `split`, `statusbar`, `git`, `watch`, `editor`, `lsp`, `completion`, `hover`, `terminal`, `theme`, `config`, `cli`, `ui`, `e2e`.
- Don't add `Co-Authored-By` trailers for AI agents.

## Releases

release-please runs on every push to `main` and keeps a release PR open. Merging that PR tags the release, writes `CHANGELOG.md`, and attaches the static `qd` binaries and `SHA256SUMS` that `install.sh` downloads. Commit types set the version: `feat:` bumps the minor version, `fix:` the patch. Before 1.0, a breaking change also bumps the minor.
