//! Snapshot and integration tests: temp git repos built with git2, rendered
//! through ratatui's `TestBackend`.

use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use git2::{Repository, RepositoryInitOptions, Signature};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app::{App, Msg, Options};
use crate::config::{Config, State};
use crate::git::repo::GitRepo;

pub const MAIN_GO_HEAD: &str = "package main

import (
\t\"fmt\"
\t\"os\"

\t\"example.com/quickdiff/internal/ui\"
)

func main() {
\tif err := ui.Run(os.Args[1:]); err != nil {
\t\tfmt.Fprintln(os.Stderr, err)
\t\tos.Exit(1)
\t}
}
";

pub const MAIN_GO_WORK: &str = "package main

import (
\t\"fmt\"
\t\"os\"

\t\"example.com/quickdiff/internal/ui\"
)

func main() {
\targs := os.Args[1:]
\tif err := ui.Run(args); err != nil {
\t\tfmt.Fprintln(os.Stderr, \"quickdiff:\", err)
\t\tos.Exit(1)
\t}
}
";

pub const TREE_GO_HEAD: &str = "package tree

// Tree holds the file hierarchy for the repository.
type Tree struct {
\troot  *Node
}

// New builds an empty tree.
func New() *Tree {
\treturn &Tree{root: &Node{}}
}

// Insert adds a path to the tree.
func (t *Tree) Insert(path string) {
\tt.root.insert(splitPath(path))
}

// Walk visits every node depth first.
func (t *Tree) Walk(fn func(*Node)) {
\tt.root.walk(fn)
}
";

pub const TREE_GO_WORK: &str = "package tree

// Tree holds the file hierarchy for the repository.
type Tree struct {
\troot  *Node
\tcache []*Node
\tdirty bool
}

// New builds an empty tree.
func New() *Tree {
\treturn &Tree{root: &Node{}, dirty: true}
}

// Insert adds a path to the tree.
func (t *Tree) Insert(path string) {
\tt.root.insert(splitPath(path))
\tt.dirty = true
}

// Walk visits every node depth first.
func (t *Tree) Walk(fn func(*Node)) {
\tfor _, n := range t.flat() {
\t\tfn(n)
\t}
}
";

/// A temp repo: `head` files are committed, then `work` is applied
/// (`Some` writes, `None` deletes).
pub struct TestRepo {
    pub dir: TempDir,
}

impl TestRepo {
    pub fn new(head: &[(&str, &str)], work: &[(&str, Option<&str>)]) -> TestRepo {
        let dir = tempfile::Builder::new()
            .prefix("qd-test-")
            .tempdir()
            .unwrap();
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main");
        let repo = Repository::init_opts(dir.path(), &opts).unwrap();
        for (p, c) in head {
            write(dir.path(), p, c);
        }
        if !head.is_empty() {
            commit_all(&repo, "initial");
        }
        for (p, c) in work {
            match c {
                Some(c) => write(dir.path(), p, c),
                None => std::fs::remove_file(dir.path().join(p)).unwrap(),
            }
        }
        TestRepo { dir }
    }

    /// The default fixture (mirrors the prototype's sample project).
    pub fn fixture() -> TestRepo {
        TestRepo::new(
            &[
                ("cmd/quickdiff/main.go", MAIN_GO_HEAD),
                ("internal/tree/tree.go", TREE_GO_HEAD),
                (
                    "internal/tree/node.go",
                    "package tree\n\ntype Node struct{}\n",
                ),
                ("internal/diff/parser.go", "package diff\n"),
                ("internal/git/status.go", "package git\n"),
                (
                    "internal/ui/model.go",
                    "package ui\n\ntype Model struct {\n\twidth int\n}\n",
                ),
                ("internal/ui/keys.go", "package ui\n"),
                (
                    "internal/ui/help.go",
                    "package ui\n\nfunc Help() string {\n\treturn \"help\"\n}\n",
                ),
                ("go.mod", "module example.com/quickdiff\n\ngo 1.22\n"),
                ("README.md", "# quickdiff\n"),
                ("Makefile", "build:\n\tgo build ./...\n"),
                (".gitignore", "/bin\n*.log\n"),
            ],
            &[
                ("cmd/quickdiff/main.go", Some(MAIN_GO_WORK)),
                ("internal/tree/tree.go", Some(TREE_GO_WORK)),
                (
                    "internal/ui/model.go",
                    Some("package ui\n\ntype Model struct {\n\twidth int\n\tfocus int\n}\n"),
                ),
                (
                    "internal/tree/tree_test.go",
                    Some("package tree\n\nimport \"testing\"\n"),
                ),
                (
                    "internal/diff/hunk.go",
                    Some("package diff\n\ntype Hunk struct{}\n"),
                ),
                ("internal/git/watch.go", Some("package git\n")),
                ("internal/ui/help.go", None),
                ("debug.log", Some("ignored\n")),
            ],
        )
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn write(&self, rel: &str, content: &str) {
        write(self.path(), rel, content);
    }

    pub fn commit(&self, msg: &str) {
        let repo = Repository::open(self.path()).unwrap();
        commit_all(&repo, msg);
    }
}

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

fn commit_all(repo: &Repository, msg: &str) {
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.update_all(["*"].iter(), None).unwrap();
    index.write().unwrap();
    let tree_id = index.write_tree().unwrap();
    let tree = repo.find_tree(tree_id).unwrap();
    let sig = Signature::now("qd-test", "qd@test.invalid").unwrap();
    let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(Some("HEAD"), &sig, &sig, msg, &tree, &parents)
        .unwrap();
}

pub struct Harness {
    pub app: App,
    pub rx: UnboundedReceiver<Msg>,
    pub w: u16,
    pub h: u16,
}

impl Harness {
    pub fn new(repo: &TestRepo, cfg: Config, opts: Options, w: u16, h: u16) -> Harness {
        let (git, pre) = GitRepo::discover(repo.path()).unwrap();
        let (tx, rx) = unbounded_channel();
        let opts = Options {
            sync_scan: true,
            no_watch: true,
            no_lsp: true,
            preselect: opts.preselect.or(pre),
            ..opts
        };
        let app = App::new(cfg, State::default(), opts, git, tx, (w, h));
        Harness { app, rx, w, h }
    }

    pub fn fixture(w: u16, h: u16) -> (TestRepo, Harness) {
        let repo = TestRepo::fixture();
        let h = Harness::new(&repo, Config::default(), Options::default(), w, h);
        (repo, h)
    }

    pub fn key(&mut self, code: KeyCode) {
        self.key_mod(code, KeyModifiers::NONE);
    }

    pub fn key_mod(&mut self, code: KeyCode, m: KeyModifiers) {
        self.app.update(Msg::Key(KeyEvent {
            code,
            modifiers: m,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }));
        self.app.after_batch();
    }

    pub fn chars(&mut self, s: &str) {
        for c in s.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    /// Select a tree node by path (expanding its ancestors).
    pub fn select(&mut self, path: &str) {
        let id = self.app.tree.get(path).expect("path in tree");
        self.app.tree.expand_ancestors(id);
        self.app.refresh_visible();
        self.app.select(id);
    }

    pub fn draw(&mut self) -> String {
        let mut t = Terminal::new(TestBackend::new(self.w, self.h)).unwrap();
        t.draw(|f| crate::ui::render(&mut self.app, f)).unwrap();
        buffer_text(t.backend().buffer())
    }

    /// Like `fixture`, with the real file watcher running.
    pub fn watched(repo: &TestRepo, w: u16, h: u16) -> Harness {
        let (git, _) = GitRepo::discover(repo.path()).unwrap();
        let (tx, rx) = unbounded_channel();
        let opts = Options {
            sync_scan: true,
            no_lsp: true,
            ..Options::default()
        };
        let app = App::new(Config::default(), State::default(), opts, git, tx, (w, h));
        Harness { app, rx, w, h }
    }

    /// Process queued messages until `pred` holds (or panic after 5 s).
    pub fn pump_until(&mut self, what: &str, pred: impl Fn(&App) -> bool) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            while let Ok(m) = self.rx.try_recv() {
                self.app.update(m);
            }
            self.app.after_batch();
            if pred(&self.app) {
                return;
            }
            assert!(
                std::time::Instant::now() < end,
                "timed out waiting for {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    pub fn fs_changed(&mut self, paths: &[&str]) {
        self.app.update(Msg::FsChanged(
            paths.iter().map(|s| s.to_string()).collect(),
        ));
        self.app.after_batch();
    }

    pub fn resize(&mut self, w: u16, h: u16) {
        self.w = w;
        self.h = h;
        self.app.update(Msg::Resize(w, h));
    }
}

pub fn buffer_text(b: &ratatui::buffer::Buffer) -> String {
    use unicode_width::UnicodeWidthStr;
    let mut out = String::new();
    for y in 0..b.area.height {
        let mut line = String::new();
        let mut skip = 0;
        for x in 0..b.area.width {
            // The cell after a two-column character is hidden behind it, as
            // on a real terminal.
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let sym = b[(x, y)].symbol();
            skip = sym.width().saturating_sub(1);
            line.push_str(sym);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The bottom bar (last row).
pub fn bar(screen: &str) -> String {
    screen.lines().last().unwrap_or("").to_string()
}

mod m1 {
    use super::*;
    use crate::git::status::Status;

    #[test]
    fn startup_layout_wide() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let s = h.draw();
        insta::assert_snapshot!("modified_unified_full_120x40", s);
        assert!(s.starts_with(" Files  all [f]"));
        assert!(bar(&s).contains("⎇ main"));
        assert!(bar(&s).contains("1/7 changed"));
    }

    #[test]
    fn startup_layout_70() {
        let (_r, mut h) = Harness::fixture(70, 30);
        let s = h.draw();
        insta::assert_snapshot!("modified_unified_full_70x30", s);
    }

    #[test]
    fn statuses_and_ignored() {
        let (_r, h) = Harness::fixture(120, 40);
        let st = |p: &str| h.app.files.get(p).map(|i| i.status);
        assert_eq!(st("cmd/quickdiff/main.go"), Some(Status::Modified));
        assert_eq!(st("internal/tree/tree_test.go"), Some(Status::Added));
        assert_eq!(st("internal/ui/help.go"), Some(Status::Deleted));
        assert_eq!(st("README.md"), Some(Status::Clean));
        assert_eq!(st("debug.log"), None, "ignored files are not listed");
        let tt = h.app.files["internal/tree/tree.go"].clone();
        assert_eq!((tt.add, tt.del), (7, 2));
    }

    #[test]
    fn counter_i_of_n() {
        let (_r, mut h) = Harness::fixture(120, 40);
        assert_eq!(h.app.changed_counter(), (Some(1), 7));
        h.select("internal/tree/tree.go");
        // order: main.go, hunk.go, watch.go, tree.go, tree_test.go, help.go, model.go
        assert_eq!(h.app.changed_counter(), (Some(4), 7));
        h.select("README.md");
        assert_eq!(h.app.changed_counter(), (None, 7));
        assert!(bar(&h.draw()).contains(" 7 changed"));
        h.select("internal/tree");
        assert_eq!(h.app.changed_counter(), (None, 7));
    }

    #[test]
    fn tree_navigation_selects_and_shows_diff() {
        let (_r, mut h) = Harness::fixture(120, 40);
        for _ in 0..10 {
            h.key(KeyCode::Char('j'));
        }
        let s = h.draw();
        let title = s.lines().next().unwrap();
        assert!(title.contains("internal/tree/tree.go  modified"), "{title}");
        assert!(title.contains("+7 −2"), "{title}");
        assert!(s.contains("         6  +     cache []*Node"), "{s}");
    }

    #[test]
    fn empty_repo_counts_everything_as_added() {
        let r = TestRepo::new(&[], &[("a.txt", Some("one\n")), ("b/c.txt", Some("two\n"))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        assert_eq!(h.app.files["a.txt"].status, Status::Added);
        assert_eq!(h.app.changed_counter().1, 2);
        let s = h.draw();
        assert!(bar(&s).contains("⎇ main"));
    }

    #[test]
    fn clean_repo_message() {
        let r = TestRepo::new(&[("a.txt", "one\n")], &[]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        assert!(h.draw().contains("working tree clean"));
    }

    #[test]
    fn deleted_and_added_views() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.select("internal/ui/help.go");
        let s = h.draw();
        assert!(s.contains("internal/ui/help.go  deleted"));
        assert!(s.contains("    1       − package ui"), "{s}");
        h.select("internal/tree/tree_test.go");
        let s = h.draw();
        assert!(s.contains("added"));
        assert!(s.contains("         1  + package tree"), "{s}");
    }

    #[test]
    fn unchanged_file_has_no_signs() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.select("go.mod");
        let s = h.draw();
        assert!(s.contains("go.mod  unchanged"));
        // only the new line-number column for unchanged files
        assert!(s.contains("│    1    module example.com/quickdiff"), "{s}");
        assert!(!s.contains("    1    1    module"), "{s}");
        // a changed file still shows both columns
        h.select("cmd/quickdiff/main.go");
        assert!(h.draw().contains("    1    1    package main"));
        assert!(!s.lines().next().unwrap().contains("unified [s]"));
    }

    #[test]
    fn binary_file_message() {
        let r = TestRepo::new(&[("img.bin", "a\0b")], &[("img.bin", Some("a\0bc"))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("img.bin");
        assert!(h.draw().contains("binary file changed (1 KB → 1 KB)"));
    }

    #[test]
    fn detached_head_shows_short_sha() {
        let r = TestRepo::new(&[("a.txt", "one\n")], &[]);
        let repo = Repository::open(r.path()).unwrap();
        let oid = repo.head().unwrap().target().unwrap();
        repo.set_head_detached(oid).unwrap();
        let h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        assert_eq!(h.app.branch, oid.to_string()[..7]);
    }

    #[test]
    fn focus_moves_with_tab() {
        let (_r, mut h) = Harness::fixture(120, 40);
        assert_eq!(h.app.focus, crate::app::Focus::Tree);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.focus, crate::app::Focus::Diff);
        h.key_mod(KeyCode::Left, KeyModifiers::ALT);
        assert_eq!(h.app.focus, crate::app::Focus::Tree);
    }
}

mod m2 {
    use super::*;
    use crate::config::{ContextMode, Filter, ViewMode};
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    fn long(changed: bool) -> String {
        let mut s = String::from("package long\n\n");
        for i in 1..=298 {
            if changed && (i == 20 || i == 250) {
                s.push_str(&format!("var v{i} = {} // changed\n", i * 1000));
            } else {
                s.push_str(&format!("var v{i} = {i}\n"));
            }
        }
        s
    }

    fn long_repo() -> TestRepo {
        TestRepo::new(
            &[
                ("a/long.go", &long(false)),
                ("b/other.go", "package other\n"),
            ],
            &[
                ("a/long.go", Some(&long(true))),
                ("b/other.go", Some("package other\n\nvar x = 1\n")),
            ],
        )
    }

    fn mouse(h: &mut Harness, kind: MouseEventKind, x: u16, y: u16) {
        h.app.update(Msg::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    #[test]
    fn snapshots_hunks_mode() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let repo = TestRepo::fixture();
            let cfg = Config {
                diff_context: ContextMode::Hunks,
                ..Config::default()
            };
            let mut h = Harness::new(&repo, cfg, Options::default(), w, ht);
            h.select("internal/tree/tree.go");
            insta::assert_snapshot!(format!("hunks_{w}x{ht}"), h.draw());
        }
    }

    #[test]
    fn snapshots_split_view() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let repo = TestRepo::fixture();
            let opts = Options {
                view: Some(ViewMode::Split),
                ..Options::default()
            };
            let mut h = Harness::new(&repo, Config::default(), opts, w, ht);
            h.select("internal/tree/tree.go");
            // at 70 columns split is unavailable: the snapshot shows unified
            insta::assert_snapshot!(format!("split_{w}x{ht}"), h.draw());
        }
    }

    #[test]
    fn snapshots_directory_selected() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let (_r, mut h) = Harness::fixture(w, ht);
            h.select("internal");
            let s = h.draw();
            assert!(s.contains("changed under this folder"));
            insta::assert_snapshot!(format!("directory_{w}x{ht}"), s);
        }
    }

    #[test]
    fn snapshots_filter_changed() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let (_r, mut h) = Harness::fixture(w, ht);
            h.chars("f");
            if w < 90 {
                h.chars("t");
            }
            let s = h.draw();
            assert!(s.contains("changed only [f]"));
            assert!(!s.contains("README.md"));
            insta::assert_snapshot!(format!("filter_changed_{w}x{ht}"), s);
        }
    }

    #[test]
    fn snapshot_narrow_overlay() {
        let (_r, mut h) = Harness::fixture(70, 30);
        assert_eq!(h.app.focus, crate::app::Focus::Diff);
        h.chars("t");
        assert_eq!(h.app.focus, crate::app::Focus::Tree);
        let s = h.draw();
        assert!(s.starts_with(" Files  all [f]"));
        insta::assert_snapshot!("narrow_overlay_70x30", s);
        // opening a file closes the overlay
        h.key(KeyCode::Enter);
        assert!(!h.app.overlay_open);
        assert_eq!(h.app.focus, crate::app::Focus::Diff);
    }

    #[test]
    fn next_change_moves_by_hunk_then_file() {
        let r = long_repo();
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        assert_eq!(h.app.current_path().as_deref(), Some("a/long.go"));
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("]");
        // hunk 1 starts at line 19 (3 lines of context above line 22)
        assert_eq!(h.app.scroll_y, 18);
        h.chars("]");
        // the − row of the first change adds one row before hunk 2's line 249
        assert_eq!(h.app.scroll_y, 249, "jumps straight to hunk 2, no paging");
        h.chars("]");
        assert_eq!(h.app.current_path().as_deref(), Some("b/other.go"));
        assert_eq!(h.app.scroll_y, 0);
        // backwards: previous file, at its last hunk
        h.chars("[");
        assert_eq!(h.app.current_path().as_deref(), Some("a/long.go"));
        assert_eq!(h.app.scroll_y, 249);
        h.chars("[");
        assert_eq!(h.app.scroll_y, 18);
        h.chars("[");
        // before the first hunk of the first file: wraps to the last file
        assert_eq!(h.app.current_path().as_deref(), Some("b/other.go"));
    }

    #[test]
    fn next_change_in_hunks_mode_puts_header_on_top() {
        let r = long_repo();
        let opts = Options {
            context: Some(ContextMode::Hunks),
            ..Options::default()
        };
        let mut h = Harness::new(&r, Config::default(), opts, 120, 40);
        let s = h.draw();
        assert!(s.contains("@@ -19,7 +19,7 @@"));
        h.key(KeyCode::Tab);
        h.chars("]");
        // hunk 1 is already at the top (row 0): ] goes to hunk 2's header
        let s = h.draw();
        assert_eq!(h.app.scroll_y, 10); // header + 8 rows + blank
        assert!(
            s.lines().nth(1).unwrap().contains("@@ -249,7 +249,7 @@"),
            "{s}"
        );
    }

    #[test]
    fn directory_navigation_moves_between_changed_files() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.key(KeyCode::Tab);
        h.select("internal");
        h.chars("]");
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/diff/hunk.go")
        );
        h.select("internal");
        h.chars("[");
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("cmd/quickdiff/main.go")
        );
    }

    #[test]
    fn n_wraps_and_reveals_collapsed() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let id = h.app.tree.get("internal").unwrap();
        h.app.tree.nodes[id].expanded = false;
        h.app.refresh_visible();
        h.chars("n");
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/diff/hunk.go")
        );
        assert!(h.app.tree.nodes[id].expanded, "ancestors are expanded");
        h.chars("NN");
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/ui/model.go")
        );
    }

    #[test]
    fn filter_switch_selects_first_changed() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.select("README.md");
        h.chars("f");
        assert_eq!(h.app.filter, Filter::Changed);
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("cmd/quickdiff/main.go")
        );
        h.chars("f");
        assert_eq!(h.app.filter, Filter::All);
    }

    #[test]
    fn mouse_clicks_buttons_and_rows() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let s = h.draw();
        let row = s.lines().position(|l| l.contains("README.md")).unwrap() as u16;
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), 5, row);
        assert_eq!(h.app.current_path().as_deref(), Some("README.md"));
        // the [f] label toggles the filter
        h.draw();
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), 9, 0);
        assert_eq!(h.app.filter, Filter::Changed);
        // ▼ in the bottom bar: next change (main.go's hunk)
        h.draw();
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("cmd/quickdiff/main.go")
        );
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), 118, 39);
        assert_eq!(h.app.scroll_y, 7);
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), 118, 39);
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/diff/hunk.go")
        );
        // ◧ hides the tree
        h.draw();
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), 1, 39);
        assert!(!h.app.tree_visible);
    }

    #[test]
    fn divider_drag_clamps() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.draw();
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), 34, 5);
        assert!(h.app.dragging_divider);
        mouse(&mut h, MouseEventKind::Drag(MouseButton::Left), 50, 5);
        assert_eq!(h.app.tree_width, 50);
        mouse(&mut h, MouseEventKind::Drag(MouseButton::Left), 110, 5);
        assert_eq!(h.app.tree_width, 72, "60% of 120");
        mouse(&mut h, MouseEventKind::Drag(MouseButton::Left), 3, 5);
        assert_eq!(h.app.tree_width, 24);
        mouse(&mut h, MouseEventKind::Up(MouseButton::Left), 3, 5);
        assert!(!h.app.dragging_divider);
        assert_eq!(h.app.state.tree_width, Some(24));
    }

    #[test]
    fn directory_cursor_is_highlighted() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.select("internal");
        h.key(KeyCode::Tab);
        h.key(KeyCode::Down);
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer();
        // row 0 title, row 1 the dim line, rows 2.. entries; entry 1 is selected
        assert_eq!(b[(40, 3)].bg, h.app.theme.accent_900);
        assert_ne!(b[(40, 2)].bg, h.app.theme.accent_900);
    }

    #[test]
    fn help_overlay_opens_and_closes() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.chars("?");
        let s = h.draw();
        assert!(s.contains("Key bindings"));
        assert!(s.contains("next / previous change"));
        h.key(KeyCode::Esc);
        assert!(!h.draw().contains("Key bindings"));
    }

    #[test]
    fn view_toggle_updates_state() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.chars("s");
        assert_eq!(h.app.view_mode, ViewMode::Split);
        assert_eq!(h.app.state.view, Some(ViewMode::Split));
        assert!(h.draw().lines().next().unwrap().contains("split [s]"));
    }

    #[test]
    fn resize_to_narrow_moves_focus_to_diff() {
        let (_r, mut h) = Harness::fixture(120, 40);
        assert_eq!(h.app.focus, crate::app::Focus::Tree);
        h.resize(70, 30);
        assert_eq!(h.app.focus, crate::app::Focus::Diff);
    }

    #[test]
    fn end_and_home_in_tree() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.key(KeyCode::End);
        assert_eq!(h.app.current_path().as_deref(), Some("README.md"));
        let t = std::time::Instant::now();
        assert!(h.draw().contains("README.md  unchanged"));
        assert!(
            t.elapsed() < std::time::Duration::from_secs(1),
            "{:?}",
            t.elapsed()
        );
        h.key(KeyCode::Home);
        assert_eq!(h.app.tree.nodes[h.app.selected.unwrap()].path, "cmd");
    }
}

mod m3 {
    use super::*;
    use crate::git::status::Status;

    fn status(h: &Harness, p: &str) -> Option<Status> {
        h.app.files.get(p).map(|i| i.status)
    }

    #[test]
    fn modify_add_delete_update_status_counts_and_flash() {
        let (r, mut h) = Harness::fixture(120, 40);
        assert_eq!(h.app.changed_counter(), (Some(1), 7));
        // modify a clean file
        r.write("README.md", "# quickdiff\nmore\n");
        h.fs_changed(&["README.md"]);
        assert_eq!(status(&h, "README.md"), Some(Status::Modified));
        assert_eq!(h.app.changed_counter(), (Some(1), 8));
        assert!(h.app.flashes.contains_key("README.md"));
        assert_eq!(h.app.files["README.md"].add, 1);
        // add a file in a new directory
        r.write("pkg/x.go", "package pkg\n");
        h.fs_changed(&["pkg/x.go"]);
        assert_eq!(status(&h, "pkg/x.go"), Some(Status::Added));
        assert!(h.app.tree.get("pkg").is_some());
        assert_eq!(h.app.changed_counter().1, 9);
        // delete a tracked file → D
        std::fs::remove_file(r.path().join("go.mod")).unwrap();
        h.fs_changed(&["go.mod"]);
        assert_eq!(status(&h, "go.mod"), Some(Status::Deleted));
        // delete an untracked file → gone
        std::fs::remove_file(r.path().join("pkg/x.go")).unwrap();
        h.fs_changed(&["pkg/x.go"]);
        assert_eq!(status(&h, "pkg/x.go"), None);
        assert!(h.app.tree.get("pkg").is_none());
        let s = h.draw();
        assert!(bar(&s).contains("1/9 changed"), "{}", bar(&s));
    }

    #[test]
    fn reverting_a_file_makes_it_clean() {
        let (r, mut h) = Harness::fixture(120, 40);
        r.write("cmd/quickdiff/main.go", MAIN_GO_HEAD);
        h.fs_changed(&["cmd/quickdiff/main.go"]);
        assert_eq!(status(&h, "cmd/quickdiff/main.go"), Some(Status::Clean));
        assert_eq!(h.app.changed_counter(), (None, 6));
        // the open (clean) buffer reloaded silently
        let s = h.draw();
        assert!(s.contains("cmd/quickdiff/main.go  unchanged"));
    }

    #[test]
    fn change_in_collapsed_dir_expands_ancestors() {
        let (r, mut h) = Harness::fixture(120, 40);
        let id = h.app.tree.get("cmd").unwrap();
        h.app.tree.nodes[id].expanded = false;
        let id2 = h.app.tree.get("cmd/quickdiff").unwrap();
        h.app.tree.nodes[id2].expanded = false;
        h.app.refresh_visible();
        r.write("cmd/quickdiff/main.go", "package main\n");
        h.fs_changed(&["cmd/quickdiff/main.go"]);
        assert!(h.app.tree.nodes[h.app.tree.get("cmd").unwrap()].expanded);
        assert!(h.app.tree.nodes[h.app.tree.get("cmd/quickdiff").unwrap()].expanded);
    }

    #[test]
    fn flash_expires_on_tick() {
        let (r, mut h) = Harness::fixture(120, 40);
        r.write("README.md", "changed\n");
        h.fs_changed(&["README.md"]);
        assert!(h.app.flashes.contains_key("README.md"));
        *h.app.flashes.get_mut("README.md").unwrap() -= crate::app::FLASH;
        h.app.update(Msg::Tick);
        assert!(h.app.flashes.is_empty());
    }

    #[test]
    fn unchanged_content_does_not_flash() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.draw(); // loads main.go's buffer, recording its disk hash
        h.fs_changed(&["cmd/quickdiff/main.go"]);
        assert!(!h.app.flashes.contains_key("cmd/quickdiff/main.go"));
    }

    #[test]
    fn pause_ignores_changes_until_resumed() {
        let (r, mut h) = Harness::fixture(120, 40);
        h.chars("w");
        assert!(!h.app.watching);
        assert!(bar(&h.draw()).contains("watching paused"));
        r.write("README.md", "changed\n");
        h.fs_changed(&["README.md"]);
        assert_eq!(status(&h, "README.md"), Some(Status::Clean));
        h.chars("w");
        assert!(bar(&h.draw()).contains("watching resumed"));
        h.pump_until("rescan", |a| {
            a.files.get("README.md").map(|i| i.status) == Some(Status::Modified)
        });
    }

    #[test]
    fn head_change_rescans() {
        let (r, mut h) = Harness::fixture(120, 40);
        r.commit("commit everything");
        h.app.update(Msg::HeadChanged);
        h.pump_until("rescan after commit", |a| a.changed_counter().1 == 0);
        assert!(h.draw().contains("working tree clean") || h.app.selected.is_some());
        assert!(h.app.flashes.contains_key("cmd/quickdiff/main.go"));
    }

    #[test]
    fn real_watcher_picks_up_changes() {
        let r = TestRepo::fixture();
        let mut h = Harness::watched(&r, 120, 40);
        // wait for the watcher to come up (it triggers a catch-up rescan)
        h.pump_until("watcher ready", |a| a.watch_ready && !a.scan_in_flight);
        r.write("README.md", "# quickdiff\nwatched\n");
        h.pump_until("README.md modified", |a| {
            a.files.get("README.md").map(|i| i.status) == Some(Status::Modified)
        });
        assert!(h.app.flashes.contains_key("README.md"));
        r.write("new.txt", "hello\n");
        h.pump_until("new.txt added", |a| {
            a.files.get("new.txt").map(|i| i.status) == Some(Status::Added)
        });
        // ignored files never show up
        r.write("ignored.log", "x\n");
        std::fs::remove_file(r.path().join("internal/ui/model.go")).unwrap();
        h.pump_until("model.go deleted", |a| {
            a.files.get("internal/ui/model.go").map(|i| i.status) == Some(Status::Deleted)
        });
        assert!(!h.app.files.contains_key("ignored.log"));
    }
}

mod m4 {
    use super::*;
    use crate::git::status::Status;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    fn click(h: &mut Harness, x: u16, y: u16) {
        h.app.update(Msg::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
        h.app.update(Msg::Mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    /// Screen cell (column, row) where `needle` starts.
    fn cell_of(screen: &str, needle: &str) -> (u16, u16) {
        for (y, l) in screen.lines().enumerate() {
            let chars: Vec<char> = l.chars().collect();
            let n: Vec<char> = needle.chars().collect();
            if let Some(x) = (0..chars.len()).find(|&i| chars[i..].starts_with(&n)) {
                return (x as u16, y as u16);
            }
        }
        panic!("{needle} not on screen");
    }

    fn ctrl(h: &mut Harness, c: char) {
        h.key_mod(KeyCode::Char(c), KeyModifiers::CONTROL);
    }

    fn text(h: &Harness, p: &str) -> String {
        h.app.buffers[p].rope.to_string()
    }

    /// Edit mode in main.go, cursor at the end of line 3 (`import (`).
    fn edit_main(h: &mut Harness) {
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        assert!(h.app.editing);
        h.key(KeyCode::Down);
        h.key(KeyCode::Down);
        h.key(KeyCode::End);
    }

    #[test]
    fn snapshots_dirty_buffer() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let (_r, mut h) = Harness::fixture(w, ht);
            edit_main(&mut h);
            h.key(KeyCode::Enter);
            h.chars("// hello");
            let s = h.draw();
            assert!(s.contains("modified ●"));
            assert!(s.contains("Ln 4, Col 9"));
            insta::assert_snapshot!(format!("dirty_buffer_{w}x{ht}"), s);
        }
    }

    #[test]
    fn snapshots_conflict_banner() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let (r, mut h) = Harness::fixture(w, ht);
            edit_main(&mut h);
            h.chars(" // mine");
            r.write("cmd/quickdiff/main.go", "package main\n// theirs\n");
            h.fs_changed(&["cmd/quickdiff/main.go"]);
            h.key(KeyCode::Esc);
            let s = h.draw();
            assert!(s.contains("File changed on disk — [r]eload  [k]eep mine"));
            insta::assert_snapshot!(format!("conflict_banner_{w}x{ht}"), s);
            h.chars("k");
            assert!(!h.draw().contains("File changed on disk"));
            assert!(text(&h, "cmd/quickdiff/main.go").contains("import ( // mine"));
        }
    }

    #[test]
    fn live_diff_and_counts_follow_typing() {
        let (_r, mut h) = Harness::fixture(120, 40);
        edit_main(&mut h);
        assert_eq!(h.app.files["cmd/quickdiff/main.go"].add, 3);
        h.key(KeyCode::Enter);
        h.chars("x");
        let s = h.draw();
        assert!(s.contains("         4  + x"), "{s}");
        assert_eq!(h.app.files["cmd/quickdiff/main.go"].add, 4);
        assert!(bar(&s).contains("+19 −9"), "{}", bar(&s));
        // editing a clean file turns it M, and undoing makes it clean again
        h.key(KeyCode::Esc);
        h.select("go.mod");
        h.draw();
        h.chars("e");
        h.chars("z");
        h.draw();
        assert_eq!(h.app.files["go.mod"].status, Status::Modified);
        assert_eq!(h.app.changed_counter(), (Some(8), 8));
        ctrl(&mut h, 'z');
        h.draw();
        assert_eq!(h.app.files["go.mod"].status, Status::Clean);
        assert!(!h.app.buffers["go.mod"].dirty);
    }

    #[test]
    fn save_writes_atomically_and_clears_dirty() {
        let (r, mut h) = Harness::fixture(120, 40);
        edit_main(&mut h);
        h.chars(" // saved");
        ctrl(&mut h, 's');
        assert!(!h.app.buffers["cmd/quickdiff/main.go"].dirty);
        let disk = std::fs::read_to_string(r.path().join("cmd/quickdiff/main.go")).unwrap();
        assert!(disk.contains("import ( // saved\n"));
        // the watcher event for our own save doesn't flash or conflict
        h.fs_changed(&["cmd/quickdiff/main.go"]);
        assert!(!h.app.flashes.contains_key("cmd/quickdiff/main.go"));
        assert!(!h.app.buffers["cmd/quickdiff/main.go"].conflict);
    }

    #[test]
    fn vertical_movement_keeps_goal_column_and_skips_deletions() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        for _ in 0..9 {
            h.key(KeyCode::Down);
        }
        // line 10 "func main() {"; go to col 6
        assert_eq!(h.app.edit_position(), Some((10, 1)));
        for _ in 0..6 {
            h.key(KeyCode::Right);
        }
        h.key(KeyCode::Down);
        // new line 11 is "\targs := …" (the two − rows are skipped); display col 7
        assert_eq!(h.app.edit_position(), Some((11, 7)));
        h.key(KeyCode::Up);
        assert_eq!(h.app.edit_position(), Some((10, 7)));
    }

    #[test]
    fn mouse_word_and_line_selection_and_drag() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let s = h.draw();
        let (x, y) = cell_of(&s, "func main()");
        let x = x + 6; // on "main"
        click(&mut h, x, y);
        assert!(h.app.editing);
        click(&mut h, x, y);
        let b = &h.app.buffers["cmd/quickdiff/main.go"];
        assert_eq!(b.selected_text().as_deref(), Some("main"));
        click(&mut h, x, y);
        let b = &h.app.buffers["cmd/quickdiff/main.go"];
        assert_eq!(b.selected_text().as_deref(), Some("func main() {\n"));
        // drag from "func" to the end of the line
        std::thread::sleep(std::time::Duration::from_millis(450));
        click(&mut h, x - 5, y);
        h.app.update(Msg::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x - 5,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
        h.app.update(Msg::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: x + 20,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
        let b = &h.app.buffers["cmd/quickdiff/main.go"];
        assert_eq!(b.selected_text().as_deref(), Some("func main() {"));
    }

    #[test]
    fn copy_cut_paste_with_internal_register() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.app.arboard_failed = true;
        edit_main(&mut h);
        h.key_mod(KeyCode::Home, KeyModifiers::SHIFT);
        ctrl(&mut h, 'c');
        assert_eq!(h.app.clipboard, "import (");
        assert!(h.app.osc_out.iter().any(|s| s.starts_with("\x1b]52;c;")));
        h.key(KeyCode::End);
        h.key(KeyCode::Enter);
        ctrl(&mut h, 'v');
        assert!(text(&h, "cmd/quickdiff/main.go").contains("import (\nimport (\n"));
        // cut with no selection takes the whole line
        ctrl(&mut h, 'x');
        assert_eq!(h.app.clipboard, "import (\n");
        assert!(!text(&h, "cmd/quickdiff/main.go").contains("import (\nimport ("));
        ctrl(&mut h, 'a');
        assert_eq!(
            h.app.buffers["cmd/quickdiff/main.go"]
                .selected_text()
                .unwrap()
                .len(),
            text(&h, "cmd/quickdiff/main.go").len()
        );
    }

    #[test]
    fn selection_is_drawn() {
        let (_r, mut h) = Harness::fixture(120, 40);
        edit_main(&mut h);
        h.key_mod(KeyCode::Home, KeyModifiers::SHIFT);
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer();
        let g = h.app.geom.unwrap();
        // line 3 is on screen row 3 (title + 2 rows)
        assert_eq!(b[(g.code_x, 3)].bg, h.app.theme.sel_on_cur);
        assert_eq!(b[(g.code_x + 20, 3)].bg, h.app.theme.sel_dim);
    }

    #[test]
    fn read_only_cases_toast() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.select("internal/ui/help.go");
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        assert!(!h.app.editing);
        assert!(bar(&h.draw()).contains("deleted file — can't edit"));
        h.select("internal");
        h.chars("e");
        assert!(!h.app.editing);
    }

    #[test]
    fn empty_file_is_editable() {
        let r = TestRepo::new(&[("a.txt", "x\n")], &[("empty.txt", Some(""))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("empty.txt");
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        assert!(h.app.editing);
        h.chars("hi");
        let s = h.draw();
        assert!(s.contains("         1  + hi"), "{s}");
    }

    #[test]
    fn quit_dialog_flow() {
        let (_r, mut h) = Harness::fixture(120, 40);
        edit_main(&mut h);
        h.chars("!");
        h.key(KeyCode::Esc);
        h.chars("q");
        assert!(!h.app.quit);
        assert!(h.draw().contains("Unsaved changes in 1 file."));
        h.chars("c");
        assert!(h.app.dialog.is_none() && !h.app.quit);
        h.chars("q");
        h.chars("d");
        assert!(h.app.quit);
    }

    #[test]
    fn ctrl_shift_z_redoes() {
        let (_r, mut h) = Harness::fixture(120, 40);
        edit_main(&mut h);
        h.chars("abc");
        ctrl(&mut h, 'z');
        assert!(!text(&h, "cmd/quickdiff/main.go").contains("abc"));
        h.key_mod(
            KeyCode::Char('z'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert!(text(&h, "cmd/quickdiff/main.go").contains("import (abc"));
    }

    #[test]
    fn split_view_edits_the_right_side() {
        let repo = TestRepo::fixture();
        let opts = Options {
            view: Some(crate::config::ViewMode::Split),
            ..Options::default()
        };
        let mut h = Harness::new(&repo, Config::default(), opts, 120, 40);
        let s = h.draw();
        let g = h.app.geom.unwrap();
        assert!(g.side_x > 60, "editable side is the right half");
        // clicking the left half does nothing
        let y = s.lines().position(|l| l.contains("func main()")).unwrap() as u16;
        click(&mut h, 45, y);
        assert!(!h.app.editing);
        click(&mut h, g.code_x + 2, y);
        assert_eq!(h.app.edit_position(), Some((10, 3)));
    }
}

mod m5 {
    use super::*;
    use crate::lsp::convert::Encoding;
    use crate::lsp_app::Diag;

    fn diag(line: u32, sc: u32, ec: u32, severity: u8) -> Diag {
        Diag {
            sl: line,
            sc,
            el: line,
            ec,
            severity,
            message: "something is wrong".into(),
            enc: Encoding::Utf16,
        }
    }

    #[test]
    fn diagnostics_marker_underline_counts_and_tree() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let p = "cmd/quickdiff/main.go".to_string();
        // line 10 (0-based 9) is "func main() {"
        h.app
            .lsp
            .diags
            .insert(p.clone(), vec![diag(9, 5, 9, 1), diag(2, 0, 6, 2)]);
        assert_eq!(h.app.diag_counts(), (1, 1));
        assert!(h.app.has_errors(&p));
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer().clone();
        let s = buffer_text(&b);
        assert!(bar(&s).contains("✖ 1  ⚠ 1"), "{}", bar(&s));
        let y = s.lines().position(|l| l.contains("func main()")).unwrap() as u16;
        let g = h.app.geom.unwrap();
        // marker replaces the left space of the new line-number column
        let new_col = g.code_x - 1 - 3 - 5;
        assert_eq!(b[(new_col, y)].symbol(), "●");
        assert_eq!(b[(new_col, y)].fg, h.app.theme.del);
        // "main" (chars 5..9) is undercurled, "func" isn't
        assert!(
            b[(g.code_x + 5, y)]
                .modifier
                .contains(crate::backend::UNDERCURL)
        );
        assert!(
            !b[(g.code_x + 1, y)]
                .modifier
                .contains(crate::backend::UNDERCURL)
        );
        // the tree letter turns red
        let ty = s
            .lines()
            .position(|l| l.contains("main.go") && l.contains(" M "))
            .unwrap() as u16;
        assert_eq!(b[(32, ty)].symbol(), "M");
        assert_eq!(b[(32, ty)].fg, h.app.theme.del);
    }

    #[test]
    fn diagnostic_popup_under_cursor() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.app
            .lsp
            .diags
            .insert("cmd/quickdiff/main.go".into(), vec![diag(9, 5, 9, 1)]);
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        for _ in 0..9 {
            h.key(KeyCode::Down);
        }
        for _ in 0..6 {
            h.key(KeyCode::Right);
        }
        let s = h.draw();
        assert!(s.contains("✖ something is wrong"), "{s}");
        h.key(KeyCode::Home);
        assert!(!h.draw().contains("something is wrong"));
    }

    #[test]
    fn utf16_diagnostic_columns() {
        let r = TestRepo::new(&[("a.go", "x\n")], &[("a.go", Some("s := \"😀\" + BAD\n"))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        // utf-16: the emoji is 2 units; "BAD" starts at char 11 = utf-16 col 12
        h.app
            .lsp
            .diags
            .insert("a.go".into(), vec![diag(0, 12, 15, 1)]);
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer().clone();
        let g = h.app.geom.unwrap();
        let s = buffer_text(&b);
        let y = s.lines().position(|l| l.contains("BAD")).unwrap() as u16;
        // display col of "B": 'x'.. "s := \"" is 6, emoji 2 wide, then "\" + " 4 → 12
        assert_eq!(b[(g.code_x + 12, y)].symbol(), "B");
        assert!(
            b[(g.code_x + 12, y)]
                .modifier
                .contains(crate::backend::UNDERCURL)
        );
        assert!(
            !b[(g.code_x + 11, y)]
                .modifier
                .contains(crate::backend::UNDERCURL)
        );
    }
}

mod m6 {
    use super::*;
    use crate::completion::Item;
    use serde_json::json;

    fn items() -> Vec<Item> {
        [
            json!({"label": "Println", "kind": 3, "detail": "func(a ...any) (n int, err error)", "insertText": "Println(${1})", "insertTextFormat": 2, "sortText": "1"}),
            json!({"label": "Printf", "kind": 3, "detail": "func(format string, a ...any)", "insertText": "Printf(${1:format}, ${2})$0", "insertTextFormat": 2, "sortText": "2"}),
            json!({"label": "Stringer", "kind": 8, "sortText": "3"}),
            json!({"label": "Version", "kind": 21, "sortText": "4"}),
        ]
        .iter()
        .filter_map(Item::from_json)
        .collect()
    }

    /// Edit mode on a new line after `import (` in main.go, with `fmt.` typed.
    fn typed_fmt(h: &mut Harness) {
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        h.key(KeyCode::Down);
        h.key(KeyCode::Down);
        h.key(KeyCode::End);
        h.key(KeyCode::Enter);
        h.chars("fmt.");
        h.app
            .open_completion("cmd/quickdiff/main.go".into(), items(), false, false);
    }

    #[test]
    fn snapshots_popup_below() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let (_r, mut h) = Harness::fixture(w, ht);
            typed_fmt(&mut h);
            let s = h.draw();
            let cur = s.lines().position(|l| l.ends_with("fmt.")).unwrap();
            let first = s.lines().position(|l| l.contains("ƒ  Println")).unwrap();
            assert!(first > cur);
            insta::assert_snapshot!(format!("completion_below_{w}x{ht}"), s);
        }
    }

    #[test]
    fn snapshots_popup_flipped() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let long: String = (1..=80).map(|i| format!("var v{i} = {i}\n")).collect();
            let r = TestRepo::new(
                &[("long.go", "package long\n")],
                &[("long.go", Some(&long))],
            );
            let mut h = Harness::new(&r, Config::default(), Options::default(), w, ht);
            h.draw();
            h.key(KeyCode::Tab);
            h.chars("e");
            h.key_mod(KeyCode::End, KeyModifiers::CONTROL);
            assert_eq!(
                h.app.edit_position().unwrap().0,
                80,
                "clamped to the last real line"
            );
            h.chars(" x.");
            h.app
                .open_completion("long.go".into(), items(), false, false);
            let s = h.draw();
            let cur = s.lines().position(|l| l.contains("= 80 x.")).unwrap();
            let first = s.lines().position(|l| l.contains("ƒ  Println")).unwrap();
            assert!(first < cur, "flipped above the cursor line\n{s}");
            insta::assert_snapshot!(format!("completion_flipped_{w}x{ht}"), s);
        }
    }

    #[test]
    fn filtering_navigation_and_snippet_stops() {
        let (_r, mut h) = Harness::fixture(120, 40);
        typed_fmt(&mut h);
        h.chars("pr");
        let c = h.app.completion.as_ref().unwrap();
        assert_eq!(c.filtered.len(), 2);
        h.key(KeyCode::Down);
        h.key(KeyCode::Down); // wraps to Println
        assert_eq!(h.app.completion.as_ref().unwrap().selected, 0);
        h.key(KeyCode::Up); // wraps to Printf
        h.key(KeyCode::Enter);
        let b = &h.app.buffers["cmd/quickdiff/main.go"];
        assert!(
            b.rope
                .to_string()
                .contains("import (\nfmt.Printf(format, )\n")
        );
        // the placeholder is selected; Tab moves to the next stop, then $0
        assert_eq!(b.selected_text().as_deref(), Some("format"));
        h.chars("\"%d\"");
        h.key(KeyCode::Tab);
        h.chars("n");
        h.key(KeyCode::Tab);
        let b = &h.app.buffers["cmd/quickdiff/main.go"];
        assert!(b.rope.to_string().contains("fmt.Printf(\"%d\", n)\n"));
        assert_eq!(b.cursor_line_col(), (3, 19));
        // a non-identifier character closes the popup
        h.app
            .open_completion("cmd/quickdiff/main.go".into(), items(), false, false);
        h.chars(" ");
        assert!(h.app.completion.is_none());
    }

    #[test]
    fn additional_edits_and_single_undo() {
        let (_r, mut h) = Harness::fixture(120, 40);
        typed_fmt(&mut h);
        let item = Item::from_json(&json!({
            "label": "Sprint",
            "kind": 3,
            "textEdit": {"range": {"start": {"line": 3, "character": 4}, "end": {"line": 3, "character": 4}}, "newText": "Sprint"},
            "additionalTextEdits": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": "// auto-import\n"}],
        }))
        .unwrap();
        h.app
            .open_completion("cmd/quickdiff/main.go".into(), vec![item], false, true);
        h.key(KeyCode::Tab);
        let t = h.app.buffers["cmd/quickdiff/main.go"].rope.to_string();
        assert!(t.starts_with("// auto-import\npackage main"));
        assert!(t.contains("import (\nfmt.Sprint\n"));
        h.key_mod(KeyCode::Char('z'), KeyModifiers::CONTROL);
        let t = h.app.buffers["cmd/quickdiff/main.go"].rope.to_string();
        assert!(t.starts_with("package main"));
        assert!(t.contains("import (\nfmt.\n"));
    }

    #[test]
    fn click_accepts_and_icons_render() {
        let (_r, mut h) = Harness::fixture(120, 40);
        typed_fmt(&mut h);
        let s = h.draw();
        assert!(s.contains("◈  Stringer") && s.contains("π  Version"), "{s}");
        let y = s.lines().position(|l| l.contains("Version")).unwrap() as u16;
        let x = s
            .lines()
            .nth(y as usize)
            .unwrap()
            .chars()
            .position(|c| c == 'V')
            .unwrap() as u16;
        h.app.update(Msg::Mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(
            h.app.buffers["cmd/quickdiff/main.go"]
                .rope
                .to_string()
                .contains("fmt.Version\n")
        );
        assert!(h.app.completion.is_none());
    }
}

mod m7 {
    use super::*;
    use serde_json::json;

    fn loc(path: &std::path::Path, line: u32, ch: u32) -> serde_json::Value {
        json!({"uri": crate::lsp::convert::path_to_uri(path), "range": {"start": {"line": line, "character": ch}, "end": {"line": line, "character": ch}}})
    }

    fn editing_main(h: &mut Harness) {
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        for _ in 0..9 {
            h.key(KeyCode::Down);
        }
    }

    #[test]
    fn single_result_jumps_and_ctrl_o_returns() {
        let (r, mut h) = Harness::fixture(120, 40);
        editing_main(&mut h);
        h.app.def_gen = 1;
        let target = r.path().join("internal/tree/node.go");
        h.app
            .on_definition_response("cmd/quickdiff/main.go".into(), 1, loc(&target, 2, 1));
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/tree/node.go")
        );
        assert!(h.app.editing);
        assert_eq!(h.app.edit_position(), Some((3, 2)));
        assert_eq!(h.app.jumps.len(), 1);
        h.key_mod(KeyCode::Char('o'), KeyModifiers::CONTROL);
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("cmd/quickdiff/main.go")
        );
        assert_eq!(h.app.edit_position(), Some((10, 1)));
    }

    #[test]
    fn target_line_sits_a_third_down() {
        let long: String = (1..=200).map(|i| format!("var v{i} = {i}\n")).collect();
        let r = TestRepo::new(
            &[("a.go", "package a\n"), ("b.go", &long)],
            &[("a.go", Some("package a\n\nvar x = 1\n"))],
        );
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        h.app.def_gen = 1;
        h.app
            .on_definition_response("a.go".into(), 1, loc(&r.path().join("b.go"), 149, 0));
        let s = h.draw();
        let row = s
            .lines()
            .position(|l| l.contains("var v150 = 150"))
            .unwrap();
        // 37 content rows; a third is 12 → row 13 on screen (after the title)
        assert_eq!(row, 1 + 12, "{s}");
    }

    #[test]
    fn several_results_open_a_picker() {
        let (r, mut h) = Harness::fixture(120, 40);
        editing_main(&mut h);
        h.app.def_gen = 1;
        let a = r.path().join("internal/tree/node.go");
        let b = r.path().join("internal/tree/tree.go");
        h.app.on_definition_response(
            "cmd/quickdiff/main.go".into(),
            1,
            json!([loc(&a, 2, 0), loc(&b, 3, 5)]),
        );
        let s = h.draw();
        assert!(s.contains("internal/tree/node.go:3"), "{s}");
        assert!(s.contains("internal/tree/tree.go:4"));
        h.key(KeyCode::Down);
        h.key(KeyCode::Enter);
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/tree/tree.go")
        );
        assert_eq!(h.app.edit_position(), Some((4, 6)));
    }

    #[test]
    fn outside_repo_opens_read_only() {
        let (_r, mut h) = Harness::fixture(120, 40);
        editing_main(&mut h);
        let ext = tempfile::tempdir().unwrap();
        let f = ext.path().join("fmt.go");
        std::fs::write(&f, "package fmt\n\nfunc Println() {}\n").unwrap();
        h.app.def_gen = 1;
        h.app
            .on_definition_response("cmd/quickdiff/main.go".into(), 1, loc(&f, 2, 5));
        let p = h.app.current_path().unwrap();
        assert!(p.starts_with("(outside repo)/"), "{p}");
        assert!(!h.app.editing, "read-only: no edit mode");
        let s = h.draw();
        assert!(s.contains("fmt.go  unchanged"));
        assert!(s.contains("func Println() {}"));
        assert!(s.contains("(outside repo)/"));
        h.chars("e");
        assert!(bar(&h.draw()).contains("outside the repo — read-only"));
    }

    #[test]
    fn hover_popup_renders_above_the_line() {
        let (_r, mut h) = Harness::fixture(120, 40);
        editing_main(&mut h);
        h.app.hover = Some(crate::hover::Hover {
            lines: crate::completion::markdown_lines(
                "```go\nfunc main()\n```\n\nmain is the entry point.",
            ),
            at: crate::hover::HoverAt::Cursor,
            scroll: 0,
        });
        let s = h.draw();
        let cur = s.lines().position(|l| l.contains("func main() {")).unwrap();
        let text = s
            .lines()
            .position(|l| l.contains("main is the entry point."))
            .unwrap();
        assert!(text < cur, "{s}");
        h.key(KeyCode::Esc);
        assert!(h.app.hover.is_none());
        assert!(h.app.editing);
    }
}

mod m8 {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn theme_falls_back_to_256_colors() {
        let t = crate::theme::Theme::new(&Default::default(), false);
        for c in [t.bg, t.text, t.accent, t.add, t.del, t.add_bg, t.sel_on_bg] {
            assert!(matches!(c, ratatui::style::Color::Indexed(_)), "{c:?}");
        }
        let r = TestRepo::fixture();
        let cfg = Config {
            truecolor: "never".into(),
            ..Config::default()
        };
        let mut h = Harness::new(&r, cfg, Options::default(), 120, 40);
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        term.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = term.backend().buffer();
        assert!(matches!(b[(0, 0)].bg, ratatui::style::Color::Indexed(_)));
    }

    #[test]
    fn config_overrides_apply() {
        let r = TestRepo::fixture();
        let cfg = Config::parse(
            r##"
default_view = "split"
diff_context = "hunks"
default_filter = "changed"
line_numbers = false
tree_guides = false
tree_width = 40
truecolor = "always"
[theme]
accent = "#ff0000"
"##,
        )
        .unwrap();
        let mut h = Harness::new(&r, cfg, Options::default(), 120, 40);
        let s = h.draw();
        assert!(s.lines().next().unwrap().contains("split [s]"));
        assert!(s.contains("changed only [f]"));
        assert!(s.contains("@@ -"));
        assert!(!s.contains("│ ▾ quickdiff/"), "no guides");
        assert!(s.contains("  ▾ quickdiff/"));
        assert_eq!(char_at_col(s.lines().nth(1).unwrap(), 40), Some('│'));
        assert_eq!(h.app.theme.accent, ratatui::style::Color::Rgb(255, 0, 0));
        // without line numbers the code starts after the sign column
        let row = s.lines().find(|l| l.contains("args := os.Args")).unwrap();
        assert!(!row.contains(" 11 "), "{row}");
    }

    #[test]
    fn cli_options_override_config_and_state() {
        let r = TestRepo::fixture();
        let cfg = Config {
            default_view: crate::config::ViewMode::Split,
            ..Config::default()
        };
        let opts = Options {
            view: Some(crate::config::ViewMode::Unified),
            preselect: Some("internal/ui/model.go".into()),
            ..Options::default()
        };
        let mut h = Harness::new(&r, cfg, opts, 120, 40);
        let s = h.draw();
        assert!(s.contains("internal/ui/model.go  modified"));
        assert!(s.lines().next().unwrap().contains("unified [s]"));
    }

    #[test]
    #[ignore = "performance check: run with `cargo test --release -- --ignored perf`"]
    fn perf_first_frame_10k_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main");
        let repo = Repository::init_opts(dir.path(), &opts).unwrap();
        for i in 0..10_000 {
            let p = dir
                .path()
                .join(format!("pkg{}/sub{}/file{i}.go", i % 50, i % 7));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, format!("package p\n\nvar X{i} = {i}\n")).unwrap();
        }
        commit_all(&repo, "many files");
        for i in 0..20 {
            let p = dir
                .path()
                .join(format!("pkg{}/sub{}/file{i}.go", i % 50, i % 7));
            std::fs::write(&p, "package p\n\nvar changed = true\n").unwrap();
        }
        let t0 = Instant::now();
        let (git, _) = GitRepo::discover(dir.path()).unwrap();
        let (tx, _rx) = unbounded_channel();
        let o = Options {
            no_watch: true,
            no_lsp: true,
            ..Options::default()
        };
        let mut app = App::new(Config::default(), State::default(), o, git, tx, (120, 40));
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        term.draw(|f| crate::ui::render(&mut app, f)).unwrap();
        let first = t0.elapsed();
        // the full scan (in the background in the app) for reference
        let t1 = Instant::now();
        let scan = crate::git::status::scan(dir.path()).unwrap();
        let scan_t = t1.elapsed();
        println!(
            "first frame: {first:?}; full scan: {scan_t:?} ({} changed)",
            scan.infos.len()
        );
        assert!(
            first < Duration::from_millis(150),
            "first frame took {first:?}"
        );
    }

    #[test]
    #[ignore = "performance check: run with `cargo test --release -- --ignored perf`"]
    fn perf_keystroke_5000_lines() {
        let head: String = (0..5000)
            .map(|i| format!("    let value_{i} = compute({i}, \"text\"); // note\n"))
            .collect();
        let mut work = head.clone();
        work = work.replacen("value_100 ", "value_100b ", 1);
        let r = TestRepo::new(&[("big.rs", &head)], &[("big.rs", Some(&work))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        term.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        h.key(KeyCode::Tab);
        h.chars("e");
        for _ in 0..2500 {
            h.key(KeyCode::Down);
        }
        term.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        // Warm up: the first edit here makes a − row appear, and highlighting
        // the HEAD side that deep is a one-time cost (see REPORT.md).
        h.chars("w");
        term.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let n = 50;
        let t0 = Instant::now();
        for i in 0..n {
            h.chars(if i % 2 == 0 { "x" } else { "y" });
            term.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        }
        let per = t0.elapsed() / n;
        println!("diff + render per keystroke on 5000 lines: {per:?}");
        assert!(per < Duration::from_millis(8), "{per:?} per keystroke");
    }
}

mod unreadable {
    use super::*;

    #[test]
    fn unchanged_binary_and_non_utf8_files_show_a_message() {
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01";
        let r = TestRepo::new(&[("a.txt", "x\n")], &[]);
        std::fs::write(r.path().join("logo.png"), png).unwrap();
        std::fs::write(r.path().join("latin1.txt"), b"caf\xe9\n").unwrap();
        r.commit("add images");
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("logo.png");
        let s = h.draw();
        assert!(s.contains("logo.png  unchanged"), "{s}");
        assert!(s.contains("binary file (1 KB) — can't show as text"), "{s}");
        assert!(!s.contains("PNG"), "no garbage rows:\n{s}");
        h.key(KeyCode::Tab);
        h.chars("e");
        assert!(!h.app.editing);
        assert!(bar(&h.draw()).contains("binary file — can't edit"));
        h.select("latin1.txt");
        let s = h.draw();
        assert!(
            s.contains("not UTF-8 text (1 KB) — can't show as text"),
            "{s}"
        );
    }

    #[test]
    fn untracked_binary_shows_a_message() {
        let r = TestRepo::new(&[("a.txt", "x\n")], &[("new.bin", Some("a\0b"))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("new.bin");
        assert!(h.draw().contains("binary file added (1 KB)"));
    }
}

mod terminal {
    use super::*;
    use crate::app::Focus;
    use crate::terminal::Term;

    fn ctrl_j(h: &mut Harness) {
        h.key_mod(KeyCode::Char('j'), KeyModifiers::CONTROL);
    }

    /// Open the panel with a fake (process-less) terminal showing `bytes`.
    fn with_detached(h: &mut Harness, bytes: &[u8]) {
        let l = h.app.layout_with_terminal(true);
        let r = l.term.unwrap();
        let mut t = Term::detached(r.height - 1, r.width);
        t.process(bytes);
        h.app.term = Some(t);
        h.app.term_open = true;
        h.app.focus = Focus::Terminal;
    }

    #[test]
    fn snapshots_terminal_panel() {
        for (w, ht) in [(120, 40), (70, 30)] {
            let (_r, mut h) = Harness::fixture(w, ht);
            with_detached(&mut h, b"$ git status --short\r\n M cmd/quickdiff/main.go\r\n?? internal/diff/hunk.go\r\n$ ");
            let s = h.draw();
            assert!(s.contains("─ Terminal ─"), "{s}");
            assert!(s.contains("?? internal/diff/hunk.go"));
            insta::assert_snapshot!(format!("terminal_panel_{w}x{ht}"), s);
        }
    }

    #[test]
    fn panel_takes_space_from_the_panes() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let before = h.app.diff_rows_height();
        with_detached(&mut h, b"");
        assert_eq!(h.app.term_rows(), 14, "35% of 40");
        assert_eq!(h.app.diff_rows_height(), before - 14);
        let s = h.draw();
        let header = s.lines().position(|l| l.starts_with("─ Terminal")).unwrap();
        assert_eq!(header, 38 - 14);
        // the tree divider joins the panel header, not the bottom separator
        assert_eq!(s.lines().nth(header).unwrap().chars().nth(34), Some('┴'));
        assert_eq!(s.lines().nth(38).unwrap().chars().nth(34), Some('─'));
    }

    #[test]
    fn keys_go_to_the_terminal_and_ctrl_j_toggles() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.app.term_shell = Some("/bin/sh".into());
        ctrl_j(&mut h);
        assert!(h.app.term_open);
        assert_eq!(h.app.focus, Focus::Terminal);
        h.draw();
        // q, Tab, f… go to the shell instead of quitting/toggling
        h.chars("echo qd-term-ok-$((40+2))");
        h.key(KeyCode::Enter);
        h.pump_until("shell output", |a| {
            a.term
                .as_ref()
                .is_some_and(|t| t.parser.screen().contents().contains("qd-term-ok-42"))
        });
        assert!(!h.app.quit);
        assert!(h.draw().contains("qd-term-ok-42"));
        // Ctrl+J while focused hides it; the shell keeps running
        ctrl_j(&mut h);
        assert!(!h.app.term_open);
        assert_eq!(h.app.focus, Focus::Tree);
        assert!(h.app.term.is_some());
        // Ctrl+J again brings the same session back
        ctrl_j(&mut h);
        assert!(h.draw().contains("qd-term-ok-42"));
        // with the panel open but focus elsewhere, Ctrl+J focuses it
        h.app.focus = Focus::Diff;
        ctrl_j(&mut h);
        assert!(h.app.term_open && h.app.focus == Focus::Terminal);
        // exiting the shell closes the panel
        h.chars("exit");
        h.key(KeyCode::Enter);
        h.pump_until("shell exit", |a| a.term.is_none());
        assert!(!h.app.term_open);
        assert_ne!(h.app.focus, Focus::Terminal);
    }

    #[test]
    fn dragging_the_header_resizes() {
        let (_r, mut h) = Harness::fixture(120, 40);
        with_detached(&mut h, b"");
        let s = h.draw();
        let y = s.lines().position(|l| l.starts_with("─ Terminal")).unwrap() as u16;
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let ev = |kind, row| {
            Msg::Mouse(MouseEvent {
                kind,
                column: 50,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        h.app.update(ev(MouseEventKind::Down(MouseButton::Left), y));
        h.app
            .update(ev(MouseEventKind::Drag(MouseButton::Left), 30));
        h.app.update(ev(MouseEventKind::Up(MouseButton::Left), 30));
        assert_eq!(h.app.term_height, Some(8));
        assert_eq!(h.app.state.term_height, Some(8));
        // can't squeeze the panes below 5 rows
        h.draw();
        h.app
            .update(ev(MouseEventKind::Down(MouseButton::Left), 30));
        h.app.update(ev(MouseEventKind::Drag(MouseButton::Left), 0));
        assert_eq!(h.app.term_height, Some(33));
    }
}
mod fileops {
    use super::*;
    use crate::git::status::Status;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    fn mouse(h: &mut Harness, kind: MouseEventKind, x: u16, y: u16) {
        h.app.update(Msg::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    fn type_name(h: &mut Harness, name: &str) {
        // clear whatever is there, then type and confirm
        h.key_mod(KeyCode::Char('u'), KeyModifiers::CONTROL);
        h.chars(name);
        h.key(KeyCode::Enter);
    }

    fn row_of(screen: &str, needle: &str) -> u16 {
        screen
            .lines()
            .position(|l| l.chars().take(34).collect::<String>().contains(needle))
            .unwrap() as u16
    }

    #[test]
    fn ctrl_n_creates_a_file_in_the_selected_folder_and_edits_it() {
        let (r, mut h) = Harness::fixture(120, 40);
        h.select("internal/tree/node.go");
        h.key_mod(KeyCode::Char('n'), KeyModifiers::CONTROL);
        let s = h.draw();
        assert!(s.contains("New file in internal/tree/"), "{s}");
        type_name(&mut h, "cache.go");
        assert!(r.path().join("internal/tree/cache.go").is_file());
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("internal/tree/cache.go")
        );
        assert_eq!(h.app.files["internal/tree/cache.go"].status, Status::Added);
        assert!(h.app.editing, "starts editing the new file");
        h.chars("package tree");
        h.key_mod(KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert_eq!(
            std::fs::read_to_string(r.path().join("internal/tree/cache.go")).unwrap(),
            "package tree"
        );
    }

    #[test]
    fn ctrl_shift_n_creates_an_empty_folder_that_shows_in_the_tree() {
        let (r, mut h) = Harness::fixture(120, 40);
        h.select("internal");
        h.key_mod(
            KeyCode::Char('N'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert!(h.draw().contains("New folder in internal/"));
        type_name(&mut h, "store");
        assert!(r.path().join("internal/store").is_dir());
        let s = h.draw();
        assert!(
            s.contains("internal/store/"),
            "the empty folder is selected\n{s}"
        );
        assert!(s.contains("▸ store/"), "{s}");
        // and new files can go straight into it
        h.key_mod(KeyCode::Char('n'), KeyModifiers::CONTROL);
        type_name(&mut h, "db.go");
        assert!(r.path().join("internal/store/db.go").is_file());
    }

    #[test]
    fn new_file_with_a_path_creates_intermediate_folders() {
        let (r, mut h) = Harness::fixture(120, 40);
        h.select("go.mod");
        h.key_mod(KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert!(h.draw().contains("New file in the repo root"));
        type_name(&mut h, "docs/guide/intro.md");
        assert!(r.path().join("docs/guide/intro.md").is_file());
        assert_eq!(h.app.current_path().as_deref(), Some("docs/guide/intro.md"));
    }

    #[test]
    fn f2_renames_a_file_and_keeps_unsaved_edits() {
        let (r, mut h) = Harness::fixture(120, 40);
        // unsaved edit in main.go
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        h.chars("// draft\n");
        h.key(KeyCode::Esc);
        assert!(h.app.is_dirty("cmd/quickdiff/main.go"));
        h.key(KeyCode::F(2));
        let s = h.draw();
        assert!(s.contains("Rename cmd/quickdiff/main.go"), "{s}");
        type_name(&mut h, "app.go");
        assert!(!r.path().join("cmd/quickdiff/main.go").exists());
        assert!(r.path().join("cmd/quickdiff/app.go").is_file());
        assert_eq!(
            h.app.current_path().as_deref(),
            Some("cmd/quickdiff/app.go")
        );
        let b = &h.app.buffers["cmd/quickdiff/app.go"];
        assert!(b.dirty && b.rope.to_string().starts_with("// draft\n"));
        // no rename detection: the old path is deleted, the new one added
        assert_eq!(h.app.files["cmd/quickdiff/main.go"].status, Status::Deleted);
        assert_eq!(h.app.files["cmd/quickdiff/app.go"].status, Status::Added);
    }

    #[test]
    fn rename_a_folder_moves_its_files() {
        let (r, mut h) = Harness::fixture(120, 40);
        h.select("internal/diff/parser.go");
        h.draw(); // opens parser.go's buffer
        h.select("internal/diff");
        h.key(KeyCode::F(2));
        type_name(&mut h, "patch");
        assert!(r.path().join("internal/patch/parser.go").is_file());
        assert!(h.app.buffers.contains_key("internal/patch/parser.go"));
        assert!(!h.app.buffers.contains_key("internal/diff/parser.go"));
        assert_eq!(
            h.app.tree.nodes[h.app.selected.unwrap()].path,
            "internal/patch"
        );
    }

    #[test]
    fn bad_names_keep_the_prompt_open() {
        let (_r, mut h) = Harness::fixture(120, 40);
        h.select("internal/tree/node.go");
        h.key(KeyCode::F(2));
        type_name(&mut h, "tree.go");
        assert!(h.app.prompt.is_some(), "existing name is refused");
        assert!(bar(&h.draw()).contains("internal/tree/tree.go already exists"));
        type_name(&mut h, "a/b.go");
        assert!(h.app.prompt.is_some());
        h.key(KeyCode::Esc);
        assert!(h.app.prompt.is_none());
    }

    #[test]
    fn delete_asks_first() {
        let (r, mut h) = Harness::fixture(120, 40);
        let s = h.draw();
        let y = row_of(&s, "README.md");
        mouse(&mut h, MouseEventKind::Down(MouseButton::Right), 5, y);
        let s = h.draw();
        assert!(s.contains("Rename") && s.contains("Delete"), "{s}");
        assert!(!s.contains("New file"), "files get rename/delete only\n{s}");
        h.key(KeyCode::Down);
        h.key(KeyCode::Enter); // Delete
        assert!(h.draw().contains("Delete README.md?"));
        h.chars("n");
        assert!(r.path().join("README.md").exists());
        h.key(KeyCode::Down); // any key works without a menu
        h.select("README.md");
        let y = row_of(&h.draw(), "README.md");
        mouse(&mut h, MouseEventKind::Down(MouseButton::Right), 5, y);
        h.key(KeyCode::Down);
        h.key(KeyCode::Enter);
        h.chars("y");
        assert!(!r.path().join("README.md").exists());
        assert_eq!(h.app.files["README.md"].status, Status::Deleted);
    }

    #[test]
    fn delete_a_folder_with_untracked_files() {
        let (r, mut h) = Harness::fixture(120, 40);
        h.select("internal/git");
        h.app.start_delete(None);
        assert!(
            h.draw()
                .contains("Delete internal/git/ and the 2 files in it?")
        );
        h.chars("y");
        assert!(!r.path().join("internal/git").exists());
        assert!(
            !h.app.files.contains_key("internal/git/watch.go"),
            "untracked: gone"
        );
        assert_eq!(
            h.app.files["internal/git/status.go"].status,
            Status::Deleted
        );
    }

    #[test]
    fn folder_and_empty_area_menus() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let s = h.draw();
        mouse(
            &mut h,
            MouseEventKind::Down(MouseButton::Right),
            5,
            row_of(&s, "internal/"),
        );
        let s = h.draw();
        for item in ["New file", "New folder", "Rename", "Delete", "Ctrl+N", "F2"] {
            assert!(s.contains(item), "{item}\n{s}");
        }
        // clicking "New folder" opens the prompt for internal/
        let (x, y) = crate::tests::cell_of_text(&s, "New folder");
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), x + 1, y);
        assert!(h.draw().contains("New folder in internal/"));
        h.key(KeyCode::Esc);
        // the empty area below the tree: new file / folder at the root
        mouse(&mut h, MouseEventKind::Down(MouseButton::Right), 5, 35);
        let s = h.draw();
        assert!(s.contains("New file") && !s.contains("Rename"), "{s}");
        h.key(KeyCode::Enter);
        assert!(h.draw().contains("New file in the repo root"));
    }
}

/// Screen cell (column, row) where `needle` starts.
pub fn cell_of_text(screen: &str, needle: &str) -> (u16, u16) {
    let n: Vec<char> = needle.chars().collect();
    for (y, l) in screen.lines().enumerate() {
        let chars: Vec<char> = l.chars().collect();
        if let Some(x) = (0..chars.len()).find(|&i| chars[i..].starts_with(&n)) {
            return (x as u16, y as u16);
        }
    }
    panic!("{needle} not on screen");
}

mod themes {
    use super::*;
    use ratatui::style::Color;

    fn ctrl_t(h: &mut Harness) {
        h.key_mod(KeyCode::Char('t'), KeyModifiers::CONTROL);
    }

    #[test]
    fn picker_previews_keeps_and_reverts() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let default_bg = h.app.theme.bg;
        ctrl_t(&mut h);
        let s = h.draw();
        for name in [
            "Color theme",
            "Quick Diff",
            "One Dark",
            "Night Owl",
            "GitHub Dark",
        ] {
            assert!(s.contains(name), "{name}\n{s}");
        }
        insta::assert_snapshot!("theme_picker_120x40", s);
        // ↓ previews One Dark immediately
        h.key(KeyCode::Down);
        assert_eq!(h.app.theme_id, "one-dark");
        assert_eq!(h.app.theme.bg, Color::Rgb(0x28, 0x2c, 0x34));
        // Esc reverts to the theme from before
        h.key(KeyCode::Esc);
        assert!(h.app.theme_picker.is_none());
        assert_eq!(h.app.theme_id, "quickdiff");
        assert_eq!(h.app.theme.bg, default_bg);
        // Enter keeps (and remembers) the selection; ↑ wraps to the end
        ctrl_t(&mut h);
        h.key(KeyCode::Up);
        assert_eq!(h.app.theme_id, "github-dark");
        h.key(KeyCode::Enter);
        assert!(h.app.theme_picker.is_none());
        assert_eq!(h.app.state.theme.as_deref(), Some("github-dark"));
        assert_eq!(h.app.theme.bg, Color::Rgb(0x0d, 0x11, 0x17));
        assert!(bar(&h.draw()).contains("theme: GitHub Dark"));
        // the whole UI repaints in the new theme
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        assert_eq!(
            t.backend().buffer()[(60, 20)].bg,
            Color::Rgb(0x0d, 0x11, 0x17)
        );
    }

    #[test]
    fn startup_theme_from_state_then_config() {
        let r = TestRepo::fixture();
        let (git, _) = GitRepo::discover(r.path()).unwrap();
        let (tx, _rx) = unbounded_channel();
        let cfg = Config {
            color_theme: Some("one-dark".into()),
            ..Config::default()
        };
        let state = State {
            theme: Some("night-owl".into()),
            ..State::default()
        };
        let opts = Options {
            sync_scan: true,
            no_watch: true,
            no_lsp: true,
            ..Options::default()
        };
        let app = App::new(cfg.clone(), state, opts.clone(), git, tx.clone(), (120, 40));
        assert_eq!(app.theme_id, "night-owl", "the last pick wins");
        let (git, _) = GitRepo::discover(r.path()).unwrap();
        let app = App::new(
            cfg,
            State::default(),
            opts.clone(),
            git,
            tx.clone(),
            (120, 40),
        );
        assert_eq!(app.theme_id, "one-dark", "then the config");
        let (git, _) = GitRepo::discover(r.path()).unwrap();
        let bad = Config {
            color_theme: Some("solarized".into()),
            ..Config::default()
        };
        let app = App::new(bad, State::default(), opts, git, tx, (120, 40));
        assert_eq!(
            app.theme_id, "quickdiff",
            "unknown ids fall back to the default"
        );
    }

    #[test]
    fn config_overrides_apply_on_top_of_a_theme() {
        let r = TestRepo::fixture();
        let mut cfg =
            Config::parse("color_theme = \"night-owl\"\n[theme]\naccent = \"#ff0000\"\n").unwrap();
        cfg.truecolor = "always".into();
        let mut h = Harness::new(&r, cfg, Options::default(), 120, 40);
        assert_eq!(h.app.theme.bg, Color::Rgb(0x01, 0x16, 0x27));
        assert_eq!(h.app.theme.accent, Color::Rgb(255, 0, 0));
        ctrl_t(&mut h);
        h.key(KeyCode::Down);
        assert_eq!(
            h.app.theme.accent,
            Color::Rgb(255, 0, 0),
            "overrides survive switching"
        );
    }

    #[test]
    fn click_chooses_a_theme() {
        let (_r, mut h) = Harness::fixture(120, 40);
        ctrl_t(&mut h);
        let s = h.draw();
        let (x, y) = crate::tests::cell_of_text(&s, "Night Owl");
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        h.app.update(Msg::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(h.app.theme_picker.is_none());
        assert_eq!(h.app.theme_id, "night-owl");
        assert_eq!(h.app.state.theme.as_deref(), Some("night-owl"));
    }
}

mod control_chars {
    use super::*;

    fn cells_with_controls(b: &ratatui::buffer::Buffer) -> Vec<(u16, u16, String)> {
        let mut bad = Vec::new();
        for y in 0..b.area.height {
            for x in 0..b.area.width {
                let s = b[(x, y)].symbol();
                if s.chars().any(char::is_control) {
                    bad.push((x, y, format!("{s:?}")));
                }
            }
        }
        bad
    }

    #[test]
    fn file_contents_never_reach_the_terminal_as_control_characters() {
        // OSC 52 (set clipboard), clear screen, CR, BS, DEL and an 8-bit CSI
        let evil = "hi\x1b]52;c;aGk=\x07there\x1b[2Jend\rcr\x08bs\x7f\u{9b}31m\x0cff\n";
        let r = TestRepo::new(&[("a.txt", "x\n")], &[("a.txt", Some(evil))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("a.txt");
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer();
        assert_eq!(cells_with_controls(b), Vec::new());
        let line = buffer_text(b)
            .lines()
            .find(|l| l.contains("hi"))
            .unwrap()
            .to_string();
        assert!(
            line.contains("hi␛]52;c;aGk=␇there␛[2Jend␍cr␈bs␡�31m␌ff"),
            "{line}"
        );
        // editing over them keeps the cursor columns consistent
        h.key(KeyCode::Tab);
        h.chars("e");
        h.key(KeyCode::End);
        assert_eq!(
            h.app.edit_position(),
            Some((1, 41)),
            "40 chars, each one column"
        );
    }

    #[test]
    fn only_newlines_break_lines() {
        // a lone CR, form feed and vertical tab stay inside their line, so the
        // buffer's lines match the diff's
        let text = "a\rb\n\x0cc\n\x0bd\n";
        let b = crate::editor::buffer::Buffer::new("x.c", text, Some(text));
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.rope.len_lines(), 4);
        let r = TestRepo::new(&[("x.c", text)], &[("x.c", Some("a\rb\n\x0cc\nz\n"))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("x.c");
        let s = h.draw();
        assert!(s.contains("    1    1    a␍b"), "{s}");
        assert!(s.contains("    2    2    ␌c"), "{s}");
        assert!(s.contains("    3       − ␋d"), "{s}");
        assert!(s.contains("         3  + z"), "{s}");
    }

    #[test]
    fn file_names_with_control_characters_are_shown_safely() {
        let r = TestRepo::new(&[("a.txt", "x\n")], &[("bad\x1b[2Jname.txt", Some("y\n"))]);
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.select("bad\x1b[2Jname.txt");
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer();
        assert_eq!(cells_with_controls(b), Vec::new());
        assert!(buffer_text(b).contains("bad␛[2Jname.txt"));
    }

    #[test]
    fn safe_grapheme_maps() {
        use crate::ui::safe_grapheme;
        assert_eq!(safe_grapheme("a"), "a");
        assert_eq!(safe_grapheme("\x1b"), "␛");
        assert_eq!(safe_grapheme("\x00"), "␀");
        assert_eq!(safe_grapheme("\x7f"), "␡");
        assert_eq!(safe_grapheme("\u{9b}"), "\u{fffd}");
        assert_eq!(safe_grapheme("\r\n"), "␍␊");
    }
}

mod scrollbar {
    use super::*;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    fn long_repo() -> TestRepo {
        let text: String = (1..=300).map(|i| format!("var v{i} = {i}\n")).collect();
        TestRepo::new(
            &[("long.go", "package long\n")],
            &[("long.go", Some(&text))],
        )
    }

    fn mouse(h: &mut Harness, kind: MouseEventKind, y: u16) {
        h.app.update(Msg::Mouse(MouseEvent {
            kind,
            column: 119,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    #[test]
    fn shown_only_when_content_is_taller_than_the_view() {
        let r = long_repo();
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        let s = h.draw();
        let col: String = s
            .lines()
            .skip(1)
            .take(37)
            .map(|l| char_at_col(l, 119).unwrap_or(' '))
            .collect();
        assert!(col.starts_with('█'), "thumb at the top: {col}");
        assert!(col.ends_with('│'));
        // the code is one column narrower: nothing drawn under the bar
        assert!(h.app.geom.unwrap().code_x + h.app.geom.unwrap().code_w <= 119);
        // a short file has no scrollbar
        let (_r2, mut h2) = Harness::fixture(120, 40);
        assert!(char_at_col(h2.draw().lines().nth(1).unwrap(), 119) != Some('█'));
        assert!(h2.app.scrollbar.is_none());
    }

    #[test]
    fn clicking_the_track_pages_and_dragging_the_thumb_scrolls() {
        let r = long_repo();
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.draw();
        let bar = h.app.scrollbar.unwrap();
        // below the thumb: page down (80% of 37 rows)
        mouse(
            &mut h,
            MouseEventKind::Down(MouseButton::Left),
            bar.y + bar.h - 1,
        );
        mouse(
            &mut h,
            MouseEventKind::Up(MouseButton::Left),
            bar.y + bar.h - 1,
        );
        assert_eq!(h.app.scroll_y, 29);
        h.draw();
        // above the thumb: page back up
        mouse(&mut h, MouseEventKind::Down(MouseButton::Left), bar.y);
        mouse(&mut h, MouseEventKind::Up(MouseButton::Left), bar.y);
        assert_eq!(h.app.scroll_y, 0);
        h.draw();
        // drag the thumb from the top to the bottom of the track
        let th = h.app.scrollbar.unwrap().thumb;
        mouse(
            &mut h,
            MouseEventKind::Down(MouseButton::Left),
            bar.y + th.top,
        );
        assert!(h.app.dragging_scrollbar);
        mouse(
            &mut h,
            MouseEventKind::Drag(MouseButton::Left),
            bar.y + bar.h - 1,
        );
        assert_eq!(h.app.scroll_y, h.app.max_scroll());
        mouse(
            &mut h,
            MouseEventKind::Drag(MouseButton::Left),
            bar.y + bar.h / 2,
        );
        let mid = h.app.scroll_y;
        assert!(mid > 100 && mid < 170, "{mid}");
        mouse(
            &mut h,
            MouseEventKind::Up(MouseButton::Left),
            bar.y + bar.h / 2,
        );
        assert!(!h.app.dragging_scrollbar);
    }

    #[test]
    fn scrolling_with_the_bar_keeps_edit_mode() {
        let r = long_repo();
        let mut h = Harness::new(&r, Config::default(), Options::default(), 120, 40);
        h.draw();
        h.key(KeyCode::Tab);
        h.chars("e");
        assert!(h.app.editing);
        let bar = h.app.scrollbar.unwrap();
        mouse(
            &mut h,
            MouseEventKind::Down(MouseButton::Left),
            bar.y + bar.h - 1,
        );
        assert!(h.app.editing);
        assert!(h.app.scroll_y > 0);
    }
}

/// The character at screen column `col` of a `buffer_text` line (two-column
/// characters such as the tree's emoji count as two columns).
pub fn char_at_col(line: &str, col: usize) -> Option<char> {
    use unicode_width::UnicodeWidthChar;
    let mut c = 0;
    for ch in line.chars() {
        let w = ch.width().unwrap_or(0);
        if c == col {
            return Some(ch);
        }
        c += w;
        if c > col {
            return None;
        }
    }
    None
}

mod icon_sets {
    use super::*;
    use crate::icons::IconSet;

    #[test]
    fn ctrl_k_picks_icons_but_stays_hover_in_edit_mode() {
        let (_r, mut h) = Harness::fixture(120, 40);
        assert_eq!(h.app.icon_set, IconSet::None, "no icons by default");
        assert!(h.draw().contains("│ │   main.go"));
        h.key_mod(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert!(h.app.icon_picker.is_some());
        let s = h.draw();
        assert!(s.contains("File icons") && s.contains("Symbols") && s.contains("Emoji"));
        h.key(KeyCode::Down);
        assert_eq!(h.app.icon_set, IconSet::Symbols);
        assert!(h.draw().contains("◆ main.go"));
        h.key(KeyCode::Down);
        assert_eq!(h.app.icon_set, IconSet::Emoji);
        assert!(h.draw().contains("🐹 main.go"));
        h.key(KeyCode::Enter);
        assert_eq!(h.app.state.icons.as_deref(), Some("emoji"));
        // in edit mode Ctrl+K is still hover, not the picker
        h.key(KeyCode::Tab);
        h.chars("e");
        assert!(h.app.editing);
        h.key_mod(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert!(h.app.icon_picker.is_none());
        assert!(h.app.lsp.diag_full, "hover/diagnostic path ran");
    }

    #[test]
    fn symbols_from_config() {
        let r = TestRepo::fixture();
        let cfg = Config::parse("icon_theme = \"symbols\"\n").unwrap();
        let mut h = Harness::new(&r, cfg, Options::default(), 120, 40);
        let s = h.draw();
        assert!(
            s.contains("▾ □ cmd/") && s.contains("│ │   ◆ main.go"),
            "{s}"
        );
    }
}

mod ctrl_hover {
    use super::*;
    use crossterm::event::{MouseEvent, MouseEventKind};

    fn moved(h: &mut Harness, x: u16, y: u16, m: KeyModifiers) {
        h.app.update(Msg::Mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: x,
            row: y,
            modifiers: m,
        }));
    }

    /// Screen column of `needle` on row `y` (all ASCII before it here, except
    /// the tree, which has no wide characters without icons).
    fn col_of(screen: &str, needle: &str) -> (u16, u16) {
        crate::tests::cell_of_text(screen, needle)
    }

    #[test]
    fn ctrl_hover_underlines_the_identifier() {
        let (_r, mut h) = Harness::fixture(120, 40);
        // pretend a language server has main.go open
        h.app.lsp.docs.insert("cmd/quickdiff/main.go".into(), 0);
        let s = h.draw();
        let (x, y) = col_of(&s, "func main() {");
        // over "main" with Ctrl held
        moved(&mut h, x + 6, y, KeyModifiers::CONTROL);
        assert_eq!(h.app.link_hover, Some((9, 5, 9)));
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| crate::ui::render(&mut h.app, f)).unwrap();
        let b = t.backend().buffer();
        use ratatui::style::Modifier;
        for dx in 5..9 {
            assert!(
                b[(x + dx, y)].modifier.contains(Modifier::UNDERLINED),
                "col {dx}"
            );
            assert_eq!(b[(x + dx, y)].fg, h.app.theme.accent_300);
        }
        assert!(
            !b[(x + 4, y)].modifier.contains(Modifier::UNDERLINED),
            "space before"
        );
        assert!(
            !b[(x + 9, y)].modifier.contains(Modifier::UNDERLINED),
            "( after"
        );
        // moving without Ctrl clears it
        moved(&mut h, x + 6, y, KeyModifiers::NONE);
        assert_eq!(h.app.link_hover, None);
        // any key clears it too
        moved(&mut h, x + 1, y, KeyModifiers::CONTROL);
        assert_eq!(h.app.link_hover, Some((9, 0, 4)), "func");
        h.key(KeyCode::Down);
        assert_eq!(h.app.link_hover, None);
    }

    #[test]
    fn nothing_on_spaces_deleted_rows_or_without_a_server() {
        let (_r, mut h) = Harness::fixture(120, 40);
        let s = h.draw();
        let (x, y) = col_of(&s, "func main() {");
        // no language server for the file: no link
        moved(&mut h, x + 6, y, KeyModifiers::CONTROL);
        assert_eq!(h.app.link_hover, None);
        h.app.lsp.docs.insert("cmd/quickdiff/main.go".into(), 0);
        // the space between words
        moved(&mut h, x + 4, y, KeyModifiers::CONTROL);
        assert_eq!(h.app.link_hover, None);
        // past the end of the line
        moved(&mut h, x + 30, y, KeyModifiers::CONTROL);
        assert_eq!(h.app.link_hover, None);
        // a − row has no definition target
        let (dx, dy) = col_of(&s, "if err := ui.Run(os.Args[1:])");
        moved(&mut h, dx + 1, dy, KeyModifiers::CONTROL);
        assert_eq!(h.app.link_hover, None);
    }
}
