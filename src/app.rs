//! App state, the `Msg` enum and `update()` (an Elm-style loop).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent};
use git2::Oid;
use ratatui::layout::Rect;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{Config, ContextMode, Filter, State, ViewMode};
use crate::diff::compute::{self, split_lines};
use crate::diff::model::{DiffOp, FileDiff, OpKind};
use crate::diff::split;
use crate::editor::buffer::Buffer;
use crate::filetree::{FileTree, NodeId};
use crate::git::repo::{GitRepo, HeadEntry};
use crate::git::status::{self, FileInfo, ScanResult, Status};
use crate::syntax::{LineCache, Syntax};
use crate::theme::Theme;
use crate::ui::layout::Layout;

/// Messages that drive `update()`.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Paste(String),
    Resize(u16, u16),
    /// Repo-relative working-tree paths that changed on disk.
    FsChanged(Vec<String>),
    /// `.git/HEAD`, `.git/index` or a ref changed: HEAD may have moved.
    HeadChanged,
    /// The watcher couldn't start.
    WatchFailed(String),
    /// The watcher is up.
    WatchReady,
    /// Output from the integrated terminal (session id, bytes).
    TermOutput(u64, Vec<u8>),
    /// The terminal's shell exited.
    TermExited(u64),
    /// Language server traffic.
    Lsp(crate::lsp::client::Event),
    /// A timer fired (completion, resolve, hover delays).
    Timer(crate::completion::Timer),
    ScanDone(Box<Result<ScanResult, String>>),
    Tick,
    /// SIGINT/SIGTERM/SIGHUP: quit now.
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Diff,
    /// The integrated terminal panel.
    Terminal,
}

/// Startup options from the CLI (each overrides config and state).
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub view: Option<ViewMode>,
    pub context: Option<ContextMode>,
    pub filter: Option<Filter>,
    pub no_watch: bool,
    pub no_lsp: bool,
    pub preselect: Option<String>,
    /// Run the initial scan inline (tests).
    pub sync_scan: bool,
    /// Write `state.toml` (off in tests).
    pub save_state: bool,
}

/// HEAD content of one path, with its line index and highlight cache.
pub struct HeadData {
    pub text: Arc<str>,
    pub starts: Vec<usize>,
    pub hl: LineCache,
}

impl HeadData {
    fn new(path: &str, text: String) -> HeadData {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' && i + 1 < text.len() {
                starts.push(i + 1);
            }
        }
        if text.is_empty() {
            starts.clear();
        }
        let hl = LineCache::new(Syntax::get().for_path(path), starts.len());
        HeadData {
            text: Arc::from(text),
            starts,
            hl,
        }
    }
}

/// One row of the diff pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DRow {
    /// Hunk header (index into `hunks`).
    Header(usize),
    Blank,
    /// Unified line (index into `ops`).
    Line(usize),
    /// The single editable line of an empty file.
    EmptyLine,
    /// Split row: op indices for the old and new side.
    Split(Option<usize>, Option<usize>),
}

/// What the diff pane shows.
#[derive(Debug, Clone)]
pub enum Content {
    /// A centered dim message.
    Message(String),
    /// A directory: the changed files below it.
    Dir { node: NodeId, entries: Vec<String> },
    /// A file diff.
    File {
        path: String,
        diff: Arc<FileDiff>,
        /// Deleted file (old content only).
        deleted: bool,
    },
}

#[derive(Debug, Clone)]
pub struct View {
    pub content: Content,
    pub rows: Vec<DRow>,
    /// Row index where each hunk starts.
    pub hunk_rows: Vec<usize>,
    /// Row of each new line (0-based line → row), `usize::MAX` if hidden.
    pub new_rows: Vec<usize>,
    pub split: bool,
}

impl View {
    fn message(m: &str) -> View {
        View {
            content: Content::Message(m.to_string()),
            rows: Vec::new(),
            hunk_rows: Vec::new(),
            new_rows: Vec::new(),
            split: false,
        }
    }
}

/// Clickable regions recorded while rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    TreeRow(NodeId),
    FilterToggle,
    ViewToggle,
    FilesButton,
    PrevChange,
    NextChange,
    Divider,
    DirEntry(String),
    DiffArea,
    TreeArea,
    /// The terminal panel's header row (drag to resize).
    TermHeader,
    /// The terminal panel's screen.
    TermArea,
    /// The diff pane's scrollbar.
    Scrollbar,
}

pub struct App {
    pub cfg: Config,
    pub theme: Theme,
    /// The active built-in theme (see `theme::PALETTES`).
    pub theme_id: String,
    pub truecolor: bool,
    /// Ctrl+T: the theme picker, when open.
    pub theme_picker: Option<crate::theme_picker::ThemePicker>,
    /// The file-tree icon set.
    pub icon_set: crate::icons::IconSet,
    /// Ctrl+K: the icon-set picker, when open.
    pub icon_picker: Option<crate::icon_picker::IconPicker>,
    pub opts: Options,
    pub repo: GitRepo,
    pub root: PathBuf,
    pub branch: String,
    pub head_tree: Option<Oid>,
    pub files: BTreeMap<String, FileInfo>,
    pub tree: FileTree,
    pub visible: Vec<NodeId>,
    pub selected: Option<NodeId>,
    pub tree_scroll: usize,
    pub focus: Focus,
    pub tree_visible: bool,
    pub overlay_open: bool,
    pub tree_width: u16,
    pub filter: Filter,
    pub view_mode: ViewMode,
    pub context: ContextMode,
    pub state: State,
    pub buffers: HashMap<String, Buffer>,
    pub heads: HashMap<String, Option<HeadData>>,
    diffs: HashMap<String, (u64, Option<Oid>, Arc<FileDiff>)>,
    pub view: View,
    view_dirty: bool,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub flashes: HashMap<String, Instant>,
    pub toast: Option<(String, Instant)>,
    pub size: (u16, u16),
    pub hits: Vec<(Rect, Hit)>,
    pub quit: bool,
    pub needs_render: bool,
    pub tx: UnboundedSender<Msg>,
    pub scanned: bool,
    pub suspend: bool,
    /// Help overlay open, with its scroll offset.
    pub help: Option<usize>,
    /// Highlighted entry in the directory view.
    pub dir_cursor: usize,
    /// Dragging the tree divider.
    pub dragging_divider: bool,
    /// File watching is on (not paused with `w`).
    pub watching: bool,
    pub watcher: Option<crate::watch::Watcher>,
    /// Hash of each file's content as last seen on disk.
    pub work_hash: HashMap<String, u64>,
    /// Flash files whose status changes in the next scan.
    pub flash_on_scan: bool,
    pub scan_in_flight: bool,
    pub rescan_pending: bool,
    pub watch_ready: bool,
    /// Edit mode (the cursor is in the diff view).
    pub editing: bool,
    /// Scroll the cursor into view after the next view rebuild.
    pub reveal_cursor: bool,
    /// A buffer changed since the last batch (diff, counts, LSP sync).
    pub buffer_edited: bool,
    pub mouse_selecting: bool,
    pub last_click: Option<(Instant, u16, u16, u8)>,
    /// Internal clipboard register (used when the system one isn't there).
    pub clipboard: String,
    pub arboard: Option<arboard::Clipboard>,
    pub arboard_failed: bool,
    /// Escape sequences to write after the next frame (OSC 52, …).
    pub osc_out: Vec<String>,
    pub dialog: Option<crate::edit::Dialog>,
    /// Code geometry of the diff pane, recorded while rendering.
    pub geom: Option<crate::edit::CodeGeom>,
    /// Files that open read-only, with the reason (e.g. outside the repo).
    pub readonly_paths: HashMap<String, String>,
    /// Whether the bar cursor shape/color is currently applied.
    cursor_shape_on: bool,
    pub lsp: crate::lsp_app::LspState,
    pub completion: Option<crate::completion::Completion>,
    pub comp_gen: u64,
    /// A completion request is due (manual?) when its timer fires.
    pub comp_due: Option<bool>,
    pub comp_inflight: Option<(usize, i64)>,
    pub comp_manual: bool,
    /// Docs for the selected item: (item index, markdown).
    pub comp_docs: Option<(usize, String)>,
    pub snippet: Option<crate::completion::SnippetSession>,
    pub hover: Option<crate::hover::Hover>,
    pub hover_gen: u64,
    pub picker: Option<crate::hover::Picker>,
    pub jumps: Vec<crate::hover::Jump>,
    pub mouse_pos: Option<(u16, u16, Instant)>,
    /// The last hover request came from the mouse.
    pub hover_mouse: bool,
    pub def_gen: u64,
    /// Files opened from outside the repo: tree key → absolute path.
    pub external: HashMap<String, PathBuf>,
    /// A file shown in the tree even if the filter would hide it (after go
    /// to definition).
    pub pinned: Option<String>,
    /// Ctrl+hover: the identifier under the mouse, underlined like a link
    /// (line, start and end char columns).
    pub link_hover: Option<(usize, usize, usize)>,
    /// The integrated terminal (kept running while the panel is hidden).
    pub term: Option<crate::terminal::Term>,
    pub term_open: bool,
    /// Panel height (header included) once the user has resized it.
    pub term_height: Option<u16>,
    pub term_seq: u64,
    /// Shell to run instead of the user's default (tests).
    pub term_shell: Option<String>,
    /// Where focus goes back to when the panel is hidden.
    pub focus_before_term: Focus,
    pub dragging_term: bool,
    /// The diff pane's scrollbar as last drawn (None when not shown).
    pub scrollbar: Option<crate::scrollbar::Bar>,
    pub dragging_scrollbar: bool,
    /// Where on the thumb the drag started (rows from its top).
    pub scrollbar_grab: u16,
    /// The name prompt for new file / new folder / rename.
    pub prompt: Option<crate::fileops::Prompt>,
    /// The tree's right-click menu.
    pub menu: Option<crate::fileops::Menu>,
    /// Folders created here that hold no files yet (git doesn't track
    /// empty folders, so the scan wouldn't list them).
    pub extra_dirs: std::collections::BTreeSet<String>,
}

pub const FLASH: Duration = Duration::from_millis(1600);
pub const TOAST: Duration = Duration::from_secs(2);

impl App {
    pub fn new(
        cfg: Config,
        state: State,
        opts: Options,
        repo: GitRepo,
        tx: UnboundedSender<Msg>,
        size: (u16, u16),
    ) -> App {
        let truecolor = crate::theme::detect_truecolor(&cfg.truecolor);
        // Theme: the last one picked (state), else config, else the default.
        let theme_id = state
            .theme
            .clone()
            .or_else(|| cfg.color_theme.clone())
            .filter(|id| crate::theme::palette(id).is_some())
            .unwrap_or_else(|| crate::theme::PALETTES[0].id.to_string());
        let theme = Theme::named(&theme_id, &cfg.theme, truecolor);
        // Icons: the last one picked (state), else config, else none.
        let icon_set = state
            .icons
            .as_deref()
            .or(cfg.icon_theme.as_deref())
            .and_then(crate::icons::IconSet::from_id)
            .unwrap_or_default();
        let root = repo.root.clone();
        // First frame: index only (fast). The full scan fills in the rest.
        let files: BTreeMap<String, FileInfo> = repo
            .repo
            .index()
            .map(|idx| {
                idx.iter()
                    .map(|e| {
                        let mut i = FileInfo::clean();
                        i.submodule = e.mode == 0o160000;
                        (String::from_utf8_lossy(&e.path).into_owned(), i)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tree = FileTree::build(files.keys().map(|p| p.as_str()));
        let filter = opts.filter.or(state.filter).unwrap_or(cfg.default_filter);
        let view_mode = opts.view.or(state.view).unwrap_or(cfg.default_view);
        let context = opts.context.unwrap_or(cfg.diff_context);
        let tree_width = state.tree_width.unwrap_or(cfg.tree_width).max(24);
        let branch = repo.branch();
        let head_tree = repo.head_tree_id();
        let mut app = App {
            cfg,
            theme,
            theme_id,
            truecolor,
            theme_picker: None,
            icon_set,
            icon_picker: None,
            opts,
            repo,
            root,
            branch,
            head_tree,
            files,
            tree,
            visible: Vec::new(),
            selected: None,
            tree_scroll: 0,
            focus: Focus::Tree,
            tree_visible: true,
            overlay_open: false,
            tree_width,
            filter,
            view_mode,
            context,
            state,
            buffers: HashMap::new(),
            heads: HashMap::new(),
            diffs: HashMap::new(),
            view: View::message(""),
            view_dirty: true,
            scroll_y: 0,
            scroll_x: 0,
            flashes: HashMap::new(),
            toast: None,
            size,
            hits: Vec::new(),
            quit: false,
            needs_render: true,
            tx,
            scanned: false,
            suspend: false,
            help: None,
            dir_cursor: 0,
            dragging_divider: false,
            watching: true,
            watcher: None,
            work_hash: HashMap::new(),
            flash_on_scan: false,
            scan_in_flight: false,
            rescan_pending: false,
            watch_ready: false,
            editing: false,
            reveal_cursor: false,
            buffer_edited: false,
            mouse_selecting: false,
            last_click: None,
            clipboard: String::new(),
            arboard: None,
            arboard_failed: false,
            osc_out: Vec::new(),
            dialog: None,
            geom: None,
            readonly_paths: HashMap::new(),
            cursor_shape_on: false,
            lsp: Default::default(),
            completion: None,
            comp_gen: 0,
            comp_due: None,
            comp_inflight: None,
            comp_manual: false,
            comp_docs: None,
            snippet: None,
            hover: None,
            hover_gen: 0,
            picker: None,
            jumps: Vec::new(),
            mouse_pos: None,
            hover_mouse: false,
            def_gen: 0,
            external: HashMap::new(),
            pinned: None,
            link_hover: None,
            term: None,
            term_open: false,
            term_height: None,
            term_seq: 0,
            term_shell: None,
            focus_before_term: Focus::Tree,
            dragging_term: false,
            scrollbar: None,
            dragging_scrollbar: false,
            scrollbar_grab: 0,
            prompt: None,
            menu: None,
            extra_dirs: Default::default(),
        };
        app.init_lsp();
        app.term_height = app.state.term_height;
        tracing::debug!("startup size {:?}", app.size);
        if app.layout().narrow {
            app.focus = Focus::Diff;
        }
        app.refresh_visible();
        if app.opts.sync_scan {
            let r = status::scan(&app.root).map_err(|e| e.to_string());
            app.apply_scan(r);
        } else {
            app.scan_in_flight = true;
            app.start_scan();
        }
        app.start_watcher();
        app
    }

    pub fn start_scan(&self) {
        let root = self.root.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = status::scan(&root).map_err(|e| e.to_string());
            let _ = tx.send(Msg::ScanDone(Box::new(r)));
        });
    }

    pub fn layout(&self) -> Layout {
        self.layout_with_terminal(self.term_open)
    }

    pub fn layout_with_terminal(&self, open: bool) -> Layout {
        let l = Layout::compute(
            self.size.0,
            self.size.1,
            self.tree_visible,
            self.overlay_open,
            self.tree_width,
        );
        if open {
            l.with_terminal(self.term_rows())
        } else {
            l
        }
    }

    /// Whether the tree pane is on screen (wide: shown; narrow: overlay open).
    pub fn tree_shown(&self) -> bool {
        let l = self.layout();
        if l.narrow {
            self.overlay_open
        } else {
            self.tree_visible
        }
    }

    // ------------------------------------------------------------------
    // Scan / status
    // ------------------------------------------------------------------

    pub fn apply_scan(&mut self, r: Result<ScanResult, String>) {
        let scan = match r {
            Ok(s) => s,
            Err(e) => {
                self.show_toast(&format!("git error: {e}"));
                return;
            }
        };
        self.scan_in_flight = false;
        if self.rescan_pending {
            self.rescan_pending = false;
            self.request_rescan();
        }
        let first = !self.scanned;
        self.scanned = true;
        let flash = std::mem::take(&mut self.flash_on_scan) && !first;
        let old_files: HashMap<String, FileInfo> = if flash {
            self.files.clone().into_iter().collect()
        } else {
            HashMap::new()
        };
        let head_moved = scan.head_tree != self.head_tree;
        self.branch = scan.branch;
        self.head_tree = scan.head_tree;
        if head_moved || first {
            self.heads.clear();
            self.diffs.clear();
        }
        let mut files: BTreeMap<String, FileInfo> = BTreeMap::new();
        for f in &scan.files {
            let mut info = FileInfo::clean();
            info.submodule = f.submodule;
            files.insert(f.path.clone(), info);
        }
        for (p, info) in scan.infos {
            files.insert(p, info);
        }
        // Buffers with unsaved edits override what's on disk.
        let dirty: Vec<String> = self
            .buffers
            .iter()
            .filter(|(_, b)| b.dirty)
            .map(|(p, _)| p.clone())
            .collect();
        for p in dirty {
            let info = self.info_from_buffer(&p);
            files.insert(p, info);
        }
        if head_moved {
            let heads: Vec<(String, Option<String>)> = self
                .buffers
                .keys()
                .map(|p| (p.clone(), self.head_text(p)))
                .collect();
            for (p, h) in heads {
                if let Some(b) = self.buffers.get_mut(&p) {
                    b.set_head(h.as_deref());
                }
            }
        }
        self.files = files;
        self.rebuild_tree();
        if first {
            self.tree.expand_changed();
            let pre = self.opts.preselect.clone();
            let target = pre
                .and_then(|p| self.tree.get(&p))
                .or_else(|| self.changed_order().first().copied());
            if let Some(id) = target {
                self.tree.expand_ancestors(id);
                self.selected = Some(id);
            }
        }
        if flash {
            self.flash_scan_changes(&old_files);
        }
        self.refresh_visible();
        self.ensure_selection_visible();
        self.view_dirty = true;
    }

    /// Rebuild the tree from `files`, keeping expansion and the selection
    /// (by path; a vanished selection moves to the row that took its place).
    pub fn rebuild_tree(&mut self) {
        let sel_path = self.selected.map(|id| self.tree.nodes[id].path.clone());
        let sel_row = self
            .selected
            .and_then(|s| self.visible.iter().position(|&v| v == s));
        let mut t = FileTree::build(self.files.keys().map(|p| p.as_str()));
        for d in &self.extra_dirs {
            t.insert_dir(d);
        }
        t.copy_expansion(&self.tree);
        self.tree = t;
        self.recount_changes();
        self.selected = sel_path.and_then(|p| self.tree.get(&p));
        self.refresh_visible();
        if self.selected.is_none()
            && let Some(row) = sel_row
            && !self.visible.is_empty()
        {
            self.selected = Some(self.visible[row.min(self.visible.len() - 1)]);
        }
        self.view_dirty = true;
    }

    /// Recompute the per-directory change counts.
    pub fn recount_changes(&mut self) {
        let changed: HashSet<String> = self
            .files
            .iter()
            .filter(|(_, i)| i.status.changed())
            .map(|(p, _)| p.clone())
            .collect();
        self.tree.set_changes(&changed);
    }

    /// HEAD content of a path as text (None when not in HEAD or binary).
    pub fn head_text(&self, rel: &str) -> Option<String> {
        if let Some(abs) = self.external.get(rel) {
            // Outside the repo there's no HEAD: show the file unchanged.
            return std::fs::read_to_string(abs).ok();
        }
        match self.repo.head_entry(self.head_tree, rel) {
            HeadEntry::Blob(oid) => self
                .repo
                .blob(oid)
                .map(|b| String::from_utf8_lossy(&b).into_owned()),
            _ => None,
        }
    }

    fn info_from_buffer(&self, rel: &str) -> FileInfo {
        let b = &self.buffers[rel];
        let work = b.file_text();
        status::file_info(&self.repo, self.head_tree, rel, Some(work.as_bytes()))
    }

    fn ensure_head(&mut self, rel: &str) {
        if !self.heads.contains_key(rel) {
            let h = self.head_text(rel).map(|t| HeadData::new(rel, t));
            self.heads.insert(rel.to_string(), h);
        }
    }

    /// Changed files in tree order.
    pub fn changed_order(&self) -> Vec<NodeId> {
        self.tree
            .files_in_order()
            .into_iter()
            .filter(|&id| {
                self.files
                    .get(&self.tree.nodes[id].path)
                    .is_some_and(|i| i.status.changed())
            })
            .collect()
    }

    /// `(i, N)`: i is the 1-based position of the selected file among changed
    /// files, or None when it isn't one of them.
    pub fn changed_counter(&self) -> (Option<usize>, usize) {
        let order = self.changed_order();
        let i = self
            .selected
            .and_then(|s| order.iter().position(|&id| id == s))
            .map(|i| i + 1);
        (i, order.len())
    }

    pub fn totals(&self) -> (u32, u32) {
        self.files
            .values()
            .filter(|i| i.status.changed())
            .fold((0, 0), |(a, d), i| (a + i.add, d + i.del))
    }

    pub fn info(&self, path: &str) -> Option<&FileInfo> {
        self.files.get(path)
    }

    // ------------------------------------------------------------------
    // Tree
    // ------------------------------------------------------------------

    pub fn refresh_visible(&mut self) {
        let keep = self
            .pinned
            .as_deref()
            .and_then(|p| self.tree.get(p))
            .filter(|id| self.selected == Some(*id));
        self.visible = self.tree.visible_keep(self.filter, keep);
    }

    pub fn ensure_selection_visible(&mut self) {
        let h = self.tree_rows_height();
        let Some(sel) = self.selected else { return };
        let Some(pos) = self.visible.iter().position(|&v| v == sel) else {
            return;
        };
        if pos < self.tree_scroll {
            self.tree_scroll = pos;
        } else if h > 0 && pos >= self.tree_scroll + h {
            self.tree_scroll = pos + 1 - h;
        }
        let max = self.visible.len().saturating_sub(h);
        self.tree_scroll = self.tree_scroll.min(max);
    }

    pub fn tree_rows_height(&self) -> usize {
        self.layout().pane_height().saturating_sub(1) as usize
    }

    pub fn select(&mut self, id: NodeId) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.scroll_y = 0;
            self.scroll_x = 0;
            self.dir_cursor = 0;
            self.view_dirty = true;
        }
        self.ensure_selection_visible();
    }

    fn move_selection(&mut self, delta: isize) {
        if self.visible.is_empty() {
            return;
        }
        let cur = self
            .selected
            .and_then(|s| self.visible.iter().position(|&v| v == s));
        let next = match cur {
            Some(c) => (c as isize + delta).clamp(0, self.visible.len() as isize - 1) as usize,
            None => 0,
        };
        self.select(self.visible[next]);
    }

    /// Open the selected node: toggle/enter a directory or open a file.
    fn open_selected(&mut self, key: KeyCode) {
        let Some(id) = self.selected else { return };
        let node = &self.tree.nodes[id];
        if node.is_dir {
            if node.expanded && key == KeyCode::Right {
                if let Some(&c) = self.visible_children(id).first() {
                    self.select(c);
                }
            } else if !node.expanded {
                self.tree.nodes[id].expanded = true;
                self.refresh_visible();
            } else if key != KeyCode::Right {
                self.tree.nodes[id].expanded = false;
                self.refresh_visible();
            }
            self.ensure_selection_visible();
        } else {
            self.open_file();
        }
    }

    fn visible_children(&self, id: NodeId) -> Vec<NodeId> {
        self.tree.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|c| self.visible.contains(c))
            .collect()
    }

    /// "Open" the selected file: focus the diff.
    pub fn open_file(&mut self) {
        self.focus = Focus::Diff;
        if self.layout().narrow {
            self.overlay_open = false;
        }
    }

    fn collapse_or_parent(&mut self) {
        let Some(id) = self.selected else { return };
        let node = &self.tree.nodes[id];
        if node.is_dir && node.expanded {
            self.tree.nodes[id].expanded = false;
            self.refresh_visible();
        } else if let Some(p) = node.parent
            && p != crate::filetree::ROOT
        {
            self.select(p);
        }
        self.ensure_selection_visible();
    }

    // ------------------------------------------------------------------
    // View (diff pane rows)
    // ------------------------------------------------------------------

    pub fn mark_view_dirty(&mut self) {
        self.view_dirty = true;
    }

    /// Effective view: split only for changed files in a wide layout.
    fn effective_split(&self, changed: bool) -> bool {
        self.view_mode == ViewMode::Split && changed && !self.layout().narrow
    }

    fn file_diff(&mut self, rel: &str) -> Arc<FileDiff> {
        let rev = self.buffers.get(rel).map(|b| b.rev).unwrap_or(0);
        if let Some((r, h, d)) = self.diffs.get(rel)
            && *r == rev
            && *h == self.head_tree
        {
            return d.clone();
        }
        let b = &self.buffers[rel];
        let head = b.head_text.clone().unwrap_or_else(|| Arc::from(""));
        let new_text = b.rope.to_string();
        let d = Arc::new(compute::diff_lines(
            &split_lines(&head),
            &split_lines(&new_text),
        ));
        self.diffs
            .insert(rel.to_string(), (rev, self.head_tree, d.clone()));
        d
    }

    /// Load a buffer for a text file if it isn't open yet.
    pub fn ensure_buffer(&mut self, rel: &str) -> bool {
        if self.buffers.contains_key(rel) {
            return true;
        }
        let bytes = match self.external.get(rel) {
            Some(abs) => std::fs::read(abs).ok(),
            None => status::read_work(&self.root, rel),
        };
        let Some(bytes) = bytes else {
            return false;
        };
        if status::is_binary(&bytes) {
            return false;
        }
        let disk = String::from_utf8_lossy(&bytes).into_owned();
        let head = self.head_text(rel);
        let b = Buffer::new(rel, &disk, head.as_deref());
        self.work_hash
            .insert(rel.to_string(), crate::live::content_hash(Some(&bytes)));
        self.buffers.insert(rel.to_string(), b);
        true
    }

    pub fn ensure_view(&mut self) {
        if !self.view_dirty {
            return;
        }
        self.view_dirty = false;
        self.view = self.build_view();
        self.clamp_scroll();
    }

    fn build_view(&mut self) -> View {
        let Some(sel) = self.selected else {
            let (_, n) = self.changed_counter();
            return View::message(if n == 0 && self.scanned {
                "working tree clean"
            } else {
                ""
            });
        };
        let node = self.tree.nodes[sel].clone();
        if node.is_dir {
            let entries: Vec<String> = self
                .tree
                .files_under(sel)
                .into_iter()
                .map(|id| self.tree.nodes[id].path.clone())
                .filter(|p| self.files.get(p).is_some_and(|i| i.status.changed()))
                .collect();
            let mut v = View::message("");
            v.content = Content::Dir { node: sel, entries };
            return v;
        }
        let path = node.path.clone();
        let info = self
            .files
            .get(&path)
            .cloned()
            .unwrap_or_else(FileInfo::clean);
        if info.submodule {
            return View::message("submodule — can't be opened");
        }
        let kb = |b: u64| b.div_ceil(1024);
        // Unchanged files never had their content checked by the status scan:
        // look before treating one as text.
        if info.status != Status::Deleted && !info.binary && !self.buffers.contains_key(&path) {
            let bytes = match self.external.get(&path) {
                Some(abs) => std::fs::read(abs).ok(),
                None => status::read_work(&self.root, &path),
            };
            match bytes {
                Some(b) if status::is_binary(&b) => {
                    if let Some(i) = self.files.get_mut(&path) {
                        i.binary = true;
                        i.new_size = b.len() as u64;
                    }
                    if info.status == Status::Clean {
                        let what = if b[..b.len().min(8000)].contains(&0) {
                            "binary file"
                        } else {
                            "not UTF-8 text"
                        };
                        return View::message(&format!(
                            "{what} ({} KB) — can't show as text",
                            kb(b.len() as u64)
                        ));
                    }
                    return View::message(&format!("binary file ({} KB)", kb(b.len() as u64)));
                }
                None => return View::message("can't read this file"),
                _ => {}
            }
        }
        if info.binary {
            return View::message(&match info.status {
                Status::Clean => format!(
                    "binary file ({} KB) — can't show as text",
                    kb(info.new_size)
                ),
                Status::Added => format!("binary file added ({} KB)", kb(info.new_size)),
                Status::Deleted => format!("binary file deleted ({} KB)", kb(info.old_size)),
                Status::Modified => format!(
                    "binary file changed ({} KB → {} KB)",
                    kb(info.old_size),
                    kb(info.new_size)
                ),
            });
        }
        if info.status != Status::Deleted && !self.ensure_buffer(&path) {
            return View::message("can't open this file as text");
        }
        let (diff, deleted) = if info.status == Status::Deleted {
            self.ensure_head(&path);
            let Some(Some(h)) = self.heads.get(&path) else {
                return View::message("");
            };
            let lines = split_lines(&h.text);
            (Arc::new(compute::diff_lines(&lines, &[])), true)
        } else {
            self.ensure_head(&path);
            (self.file_diff(&path), false)
        };
        let split = self.effective_split(diff.is_changed());
        let hunks_mode = self.context == ContextMode::Hunks && diff.is_changed();
        let mut rows = Vec::new();
        let mut hunk_rows = Vec::new();
        let push_ops = |rows: &mut Vec<DRow>, ops: &[DiffOp], r: std::ops::Range<usize>| {
            if split {
                for sr in split::pair(ops, r) {
                    rows.push(DRow::Split(sr.left, sr.right));
                }
            } else {
                rows.extend(r.map(DRow::Line));
            }
        };
        if hunks_mode {
            for (hi, h) in diff.hunks.iter().enumerate() {
                if hi > 0 {
                    rows.push(DRow::Blank);
                }
                hunk_rows.push(rows.len());
                rows.push(DRow::Header(hi));
                push_ops(&mut rows, &diff.ops, h.op_range.clone());
            }
        } else {
            push_ops(&mut rows, &diff.ops, 0..diff.ops.len());
            // Hunk start rows (the first op of each hunk, context included).
            let mut op_row = vec![usize::MAX; diff.ops.len()];
            for (ri, r) in rows.iter().enumerate() {
                match *r {
                    DRow::Line(i) => op_row[i] = ri,
                    DRow::Split(l, rr) => {
                        for i in [l, rr].into_iter().flatten() {
                            if op_row[i] == usize::MAX {
                                op_row[i] = ri;
                            }
                        }
                    }
                    _ => {}
                }
            }
            for h in &diff.hunks {
                hunk_rows.push(op_row[h.op_range.start]);
            }
        }
        if rows.is_empty() && !deleted && self.buffers.contains_key(&path) {
            // An empty file: one editable (empty) line.
            rows.push(DRow::EmptyLine);
        }
        let new_lines = diff.ops.iter().filter_map(|o| o.new_no).max().unwrap_or(0) as usize;
        let mut new_rows = vec![usize::MAX; new_lines];
        for (ri, r) in rows.iter().enumerate() {
            let op = match *r {
                DRow::Line(i) => Some(i),
                DRow::Split(_, Some(i)) => Some(i),
                _ => None,
            };
            if let Some(n) = op.and_then(|i| diff.ops[i].new_no) {
                new_rows[n as usize - 1] = ri;
            }
        }
        if rows.first() == Some(&DRow::EmptyLine) {
            new_rows = vec![0];
        }
        if !deleted {
            self.refresh_info_from_diff(&path, &diff);
        }
        View {
            content: Content::File {
                path,
                diff,
                deleted,
            },
            rows,
            hunk_rows,
            new_rows,
            split,
        }
    }

    /// Keep the file's status and counts in step with an edited buffer.
    fn refresh_info_from_diff(&mut self, path: &str, diff: &FileDiff) {
        let Some(b) = self.buffers.get(path) else {
            return;
        };
        if !b.dirty && !std::mem::take(&mut self.buffer_edited) {
            return;
        }
        let in_head = b.head_text.is_some();
        let status = if !in_head {
            Status::Added
        } else if diff.is_changed() {
            Status::Modified
        } else {
            Status::Clean
        };
        let mut info = self
            .files
            .get(path)
            .cloned()
            .unwrap_or_else(FileInfo::clean);
        info.status = status;
        info.add = diff.add;
        info.del = diff.del;
        info.new_size = b.rope.len_bytes() as u64;
        self.set_info(path, info);
    }

    /// Rows available for diff content (pane minus title and banner).
    pub fn diff_rows_height(&self) -> usize {
        let l = self.layout();
        let mut h = l.pane_height().saturating_sub(1) as usize;
        if self.conflict_banner() {
            h = h.saturating_sub(1);
        }
        h
    }

    pub fn conflict_banner(&self) -> bool {
        self.current_path()
            .and_then(|p| self.buffers.get(&p))
            .is_some_and(|b| b.conflict)
    }

    pub fn current_path(&self) -> Option<String> {
        let id = self.selected?;
        let n = &self.tree.nodes[id];
        (!n.is_dir).then(|| n.path.clone())
    }

    pub fn total_rows(&self) -> usize {
        match &self.view.content {
            Content::Dir { entries, .. } => entries.len() + 1,
            _ => self.view.rows.len(),
        }
    }

    pub fn max_scroll(&self) -> usize {
        self.total_rows().saturating_sub(self.diff_rows_height())
    }

    fn clamp_scroll(&mut self) {
        // Next/previous-change navigation may scroll past the normal end so a
        // hunk can sit at the top; never beyond the last row.
        let hard = self.total_rows().saturating_sub(1);
        self.scroll_y = self.scroll_y.min(hard);
    }

    /// Scroll by lines. Scrolling down stops at the normal end; when already
    /// past it (after next-change navigation) it stays put.
    pub fn scroll_by(&mut self, delta: isize) {
        if delta < 0 {
            self.scroll_y = self.scroll_y.saturating_sub(delta.unsigned_abs());
        } else {
            let max = self.max_scroll();
            if self.scroll_y < max {
                self.scroll_y = (self.scroll_y + delta as usize).min(max);
            }
        }
    }

    // ------------------------------------------------------------------
    // Messages
    // ------------------------------------------------------------------

    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Key(k) => {
                if self.link_hover.take().is_some() {
                    self.needs_render = true;
                }
                tracing::trace!("key {:?} {:?} {:?}", k.code, k.modifiers, k.kind);
                if k.kind != KeyEventKind::Release {
                    self.on_key(k);
                    self.needs_render = true;
                }
            }
            Msg::Mouse(m) => self.on_mouse(m),
            Msg::TermOutput(id, bytes) => self.on_term_output(id, &bytes),
            Msg::TermExited(id) => self.on_term_exited(id),
            Msg::Paste(p) => {
                if self.prompt.is_some() {
                    self.prompt_paste(&p);
                } else if self.focus == Focus::Terminal && self.term_open && self.dialog.is_none() {
                    self.term_paste(&p);
                } else if self.editing && self.dialog.is_none() {
                    self.insert_paste(&p);
                }
            }
            Msg::Resize(w, h) => {
                tracing::debug!("resize {w}x{h}");
                self.size = (w, h);
                self.view_dirty = true;
                if !self.tree_shown() {
                    self.focus = Focus::Diff;
                }
                self.ensure_selection_visible();
                self.needs_render = true;
            }
            Msg::FsChanged(paths) => self.on_fs_changed(paths),
            Msg::HeadChanged => self.on_head_changed(),
            Msg::Lsp(ev) => self.on_lsp(ev),
            Msg::Timer(t) => {
                self.on_timer(t);
                self.needs_render = true;
            }
            Msg::WatchReady => {
                self.watch_ready = true;
                self.flash_on_scan = true;
                self.request_rescan();
            }
            Msg::WatchFailed(e) => self.show_toast(&format!("watching failed: {e}")),
            Msg::ScanDone(r) => {
                self.apply_scan(*r);
                self.needs_render = true;
            }
            Msg::Tick => self.on_tick(),
            Msg::Quit => self.quit = true,
        }
    }

    fn on_tick(&mut self) {
        let now = Instant::now();
        let before = self.flashes.len();
        self.flashes.retain(|_, t| now.duration_since(*t) < FLASH);
        if self.flashes.len() != before {
            self.needs_render = true;
        }
        if let Some((_, t)) = &self.toast
            && now.duration_since(*t) >= TOAST
        {
            self.toast = None;
            self.needs_render = true;
        }
    }

    pub fn show_toast(&mut self, msg: &str) {
        self.toast = Some((msg.to_string(), Instant::now()));
        self.needs_render = true;
    }

    fn on_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        if self.prompt.is_some() {
            self.on_prompt_key(k);
            return;
        }
        if self.theme_picker.is_some() {
            self.on_theme_picker_key(k);
            return;
        }
        if self.icon_picker.is_some() {
            self.on_icon_picker_key(k);
            return;
        }
        if self.menu.is_some() {
            self.on_menu_key(k);
            return;
        }
        if self.help.is_some() {
            self.on_help_key(k);
            return;
        }
        // Ctrl+J toggles the terminal panel from anywhere (except dialogs).
        if Self::is_ctrl_j(&k) && self.dialog.is_none() {
            self.toggle_terminal();
            return;
        }
        if self.focus == Focus::Terminal && self.term_open && self.dialog.is_none() {
            self.on_term_key(k);
            return;
        }
        if self.on_modal_key(k) {
            return;
        }
        // File operations (anywhere, including edit mode).
        match k.code {
            // Ctrl+K outside edit mode (in edit mode it's hover).
            KeyCode::Char('k') if ctrl && !alt => {
                self.open_icon_picker();
                return;
            }
            KeyCode::Char('t') if ctrl && !alt => {
                self.leave_edit_mode();
                self.open_theme_picker();
                return;
            }
            KeyCode::F(2) => {
                self.start_rename(None);
                return;
            }
            KeyCode::Char('n') | KeyCode::Char('N') if ctrl => {
                let shift =
                    k.modifiers.contains(KeyModifiers::SHIFT) || k.code == KeyCode::Char('N');
                self.start_new(shift, None);
                return;
            }
            _ => {}
        }
        // Global keys.
        match k.code {
            KeyCode::Char('c') if ctrl => {
                self.request_quit();
                return;
            }
            KeyCode::Char('z') if ctrl => {
                self.suspend = true;
                return;
            }
            KeyCode::Left if alt => {
                self.focus_tree();
                return;
            }
            KeyCode::Right if alt => {
                self.focus = Focus::Diff;
                if self.layout().narrow {
                    self.overlay_open = false;
                }
                return;
            }
            KeyCode::Tab => {
                if self.tree_shown() {
                    self.focus = match self.focus {
                        Focus::Tree => Focus::Diff,
                        Focus::Diff | Focus::Terminal => Focus::Tree,
                    };
                }
                return;
            }
            _ => {}
        }
        if !ctrl
            && !alt
            && let KeyCode::Char(c) = k.code
        {
            let handled = match c {
                'q' => {
                    self.request_quit();
                    true
                }
                't' => {
                    self.toggle_tree();
                    true
                }
                'f' => {
                    self.toggle_filter();
                    true
                }
                's' => {
                    self.toggle_view();
                    true
                }
                'w' => {
                    self.toggle_watch();
                    true
                }
                'n' => {
                    self.goto_changed_file(true);
                    true
                }
                'N' => {
                    self.goto_changed_file(false);
                    true
                }
                '?' => {
                    self.help = Some(0);
                    true
                }
                _ => false,
            };
            if handled {
                return;
            }
        }
        match self.focus {
            Focus::Tree => self.on_tree_key(k),
            Focus::Diff => self.on_diff_key(k),
            Focus::Terminal => self.on_term_key(k),
        }
    }

    fn on_help_key(&mut self, k: KeyEvent) {
        let scroll = self.help.unwrap_or(0);
        match k.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter => {
                self.help = None
            }
            KeyCode::Down | KeyCode::Char('j') => self.help = Some(scroll + 1),
            KeyCode::Up | KeyCode::Char('k') => self.help = Some(scroll.saturating_sub(1)),
            KeyCode::PageDown | KeyCode::Char(' ') => self.help = Some(scroll + 10),
            KeyCode::PageUp => self.help = Some(scroll.saturating_sub(10)),
            KeyCode::Home => self.help = Some(0),
            _ => {}
        }
    }

    pub fn focus_tree(&mut self) {
        if self.layout().narrow {
            self.overlay_open = true;
        } else {
            self.tree_visible = true;
        }
        self.focus = Focus::Tree;
        self.ensure_selection_visible();
    }

    pub fn toggle_tree(&mut self) {
        if self.layout().narrow {
            self.overlay_open = !self.overlay_open;
            self.focus = if self.overlay_open {
                Focus::Tree
            } else {
                Focus::Diff
            };
        } else {
            self.tree_visible = !self.tree_visible;
            if !self.tree_visible {
                self.focus = Focus::Diff;
            }
        }
        self.ensure_selection_visible();
    }

    fn on_tree_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Home => self.move_selection(isize::MIN / 2),
            KeyCode::End => self.move_selection(isize::MAX / 2),
            KeyCode::PageUp => {
                let h = self.tree_rows_height().max(1) as isize;
                self.move_selection(-h)
            }
            KeyCode::PageDown => {
                let h = self.tree_rows_height().max(1) as isize;
                self.move_selection(h)
            }
            KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => self.open_selected(k.code),
            KeyCode::Left => self.collapse_or_parent(),
            _ => {}
        }
    }

    fn on_diff_key(&mut self, k: KeyEvent) {
        self.ensure_view();
        let page = ((self.diff_rows_height() as f32) * 0.8).max(1.0) as isize;
        if let Some(n) = self.dir_entries().map(|e| e.len()) {
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.dir_cursor = self.dir_cursor.saturating_sub(1);
                    return;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.dir_cursor = (self.dir_cursor + 1).min(n.saturating_sub(1));
                    return;
                }
                KeyCode::Enter => {
                    if let Some(p) = self.dir_entries().and_then(|e| e.get(self.dir_cursor)) {
                        let p = p.clone();
                        self.open_dir_entry(&p);
                    }
                    return;
                }
                _ => {}
            }
        }
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_by(1),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::Home => self.scroll_y = 0,
            KeyCode::End => self.scroll_y = self.max_scroll(),
            KeyCode::Left => self.scroll_x = self.scroll_x.saturating_sub(4),
            KeyCode::Right => self.scroll_x += 4,
            KeyCode::Char(']') => self.next_change(),
            KeyCode::Char('[') => self.prev_change(),
            _ => self.on_diff_key_extra(k),
        }
    }

    /// Write terminal side-channel output after a frame: cursor shape and
    /// color, clipboard (OSC 52).
    pub fn post_draw<W: std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        use crossterm::cursor::SetCursorStyle;
        if self.editing != self.cursor_shape_on {
            self.cursor_shape_on = self.editing;
            if self.editing {
                let [r, g, b] = self.theme.accent_rgb;
                crossterm::queue!(w, SetCursorStyle::SteadyBar)?;
                write!(w, "\x1b]12;#{r:02x}{g:02x}{b:02x}\x07")?;
            } else {
                crossterm::queue!(w, SetCursorStyle::DefaultUserShape)?;
                write!(w, "\x1b]112\x07")?;
            }
        }
        for s in self.osc_out.drain(..) {
            w.write_all(s.as_bytes())?;
        }
        w.flush()
    }

    /// Persist state and stop background work.
    pub fn shutdown(&mut self) {
        self.state.tree_width = Some(self.tree_width);
        self.state.filter = Some(self.filter);
        self.state.view = Some(self.view_mode);
        self.save_state();
        self.lsp_shutdown();
        self.term = None; // kills the shell
    }

    pub fn close_editor_popups(&mut self) {
        self.lsp.diag_full = false;
        self.close_completion();
        self.snippet = None;
        self.close_hover();
    }
    /// LSP keys in edit mode: Ctrl+Space (completion), Ctrl+K (hover).
    pub fn on_edit_key_lsp(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Char(' ') | KeyCode::Char('@') if ctrl => {
                self.schedule_completion(true);
                true
            }
            KeyCode::Char('k') if ctrl => {
                self.lsp.diag_full = true;
                self.request_hover(false);
                true
            }
            _ => self.on_edit_key_nav(k),
        }
    }
    pub fn cursor_moved(&mut self) {
        self.lsp.diag_full = false;
        self.close_hover();
        self.completion_after_change();
    }
    pub fn on_lsp_response(
        &mut self,
        _i: usize,
        p: crate::lsp::registry::Pending,
        r: serde_json::Value,
    ) {
        use crate::lsp::registry::Pending;
        match p {
            Pending::Completion(path, g) => self.on_completion_response(path, g, r),
            Pending::Resolve(_, g) => self.on_resolve_response(g, r),
            Pending::Hover(path, g) => self.on_hover_response(path, g, r),
            Pending::Definition(path, g) => self.on_definition_response(path, g, r),
            _ => {}
        }
    }
    pub fn render_popups(&mut self, buf: &mut ratatui::buffer::Buffer, area: Rect) {
        if self.completion.is_some() {
            self.render_completion(buf, area);
        } else if self.hover.is_some() {
            self.render_hover(buf, area);
        } else {
            self.render_diag_popup(buf, area);
        }
        self.render_picker(buf, area);
    }

    /// Called after each batch of messages, before rendering.
    pub fn after_batch(&mut self) {
        self.lsp_sync();
        if self.view_dirty {
            self.needs_render = true;
        }
    }

    /// Kind of an op in the current view.
    pub fn op(&self, i: usize) -> Option<DiffOp> {
        match &self.view.content {
            Content::File { diff, .. } => diff.ops.get(i).copied(),
            _ => None,
        }
    }

    pub fn is_dirty(&self, path: &str) -> bool {
        self.buffers.get(path).is_some_and(|b| b.dirty)
    }

    /// `(line, col)` (1-based) shown in the title while editing.
    pub fn edit_position(&self) -> Option<(usize, usize)> {
        if !self.editing {
            return None;
        }
        let b = self.current_buffer()?;
        let (line, col) = b.cursor_line_col();
        let text = crate::editor::cursor::line_text(&b.rope, line);
        let d = crate::editor::cursor::char_to_display(&text, col, self.cfg.tab_width);
        Some((line + 1, d + 1))
    }

    /// Background for a line: the editor's current line is `sel_dim` when
    /// it's a context line (added lines keep `add_bg`).
    pub fn line_bg(&self, op: DiffOp, default: ratatui::style::Color) -> ratatui::style::Color {
        if self.editing
            && op.kind == OpKind::Context
            && let (Some(n), Some(b)) = (op.new_no, self.current_buffer())
            && b.cursor_line_col().0 + 1 == n as usize
        {
            return self.theme.sel_dim;
        }
        default
    }

    /// Selection, diagnostics and cursor-line overlays for an editable line.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_line_overlays(
        &self,
        buf: &mut ratatui::buffer::Buffer,
        x: u16,
        y: u16,
        w: u16,
        line: u32,
        text: &str,
        bg: ratatui::style::Color,
    ) {
        use crate::editor::cursor::char_to_display;
        let tab = self.cfg.tab_width;
        let paint = |buf: &mut ratatui::buffer::Buffer,
                     d0: usize,
                     d1: usize,
                     f: &dyn Fn(&mut ratatui::buffer::Cell)| {
            for d in d0..d1 {
                if d < self.scroll_x || d - self.scroll_x >= w as usize {
                    continue;
                }
                if let Some(c) = buf.cell_mut((x + (d - self.scroll_x) as u16, y)) {
                    f(c);
                }
            }
        };
        if self.editing
            && let Some(b) = self.current_buffer()
            && let Some((a, e)) = b.cursor.selection()
        {
            let l = line as usize - 1;
            let ls = b
                .rope
                .line_to_char(l.min(b.rope.len_lines().saturating_sub(1)));
            let len = text.chars().count();
            let le = ls + len;
            if a <= le && e > ls {
                let d0 = char_to_display(text, a.saturating_sub(ls).min(len), tab);
                let d1 = if e > le {
                    char_to_display(text, len, tab) + 1 // the newline
                } else {
                    char_to_display(text, e - ls, tab)
                };
                let sel = self.theme.selection_over(bg);
                paint(buf, d0, d1, &|c| {
                    c.set_bg(sel);
                });
            }
        }
        if let Some((l, a, e)) = self.link_hover
            && l + 1 == line as usize
        {
            let d0 = char_to_display(text, a, tab);
            let d1 = char_to_display(text, e, tab);
            let link = self.theme.accent_300;
            paint(buf, d0, d1, &|c| {
                c.modifier.insert(ratatui::style::Modifier::UNDERLINED);
                c.set_fg(link);
            });
        }
        self.draw_diagnostics(buf, x, y, w, line, text);
    }
}
