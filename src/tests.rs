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

    pub fn resize(&mut self, w: u16, h: u16) {
        self.w = w;
        self.h = h;
        self.app.update(Msg::Resize(w, h));
    }
}

pub fn buffer_text(b: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in 0..b.area.height {
        let mut line = String::new();
        for x in 0..b.area.width {
            line.push_str(b[(x, y)].symbol());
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
        assert!(
            s.contains("    1    1    module example.com/quickdiff"),
            "{s}"
        );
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
