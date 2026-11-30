//! The editor inside the diff view (milestone 4): edit mode, keys, mouse,
//! clipboard, save, the quit dialog and the conflict banner.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::{App, Content, DRow, Focus};
use crate::editor::cursor::{self, Cursor};
use crate::editor::ops::Indent;
use crate::editor::undo::EditKind;
use crate::git::status::{self, Status};

/// A modal dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// Quitting with unsaved buffers: `[s]ave all  [d]iscard  [c]ancel`.
    Quit(usize),
    /// Confirm deleting a file or a folder (with this many files).
    Delete {
        path: String,
        is_dir: bool,
        files: usize,
    },
}

/// Where code is drawn in the diff pane (recorded while rendering).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CodeGeom {
    /// First content row on screen and the number of content rows.
    pub body_y: u16,
    pub body_h: u16,
    /// Code column of the editable (new) side and its width.
    pub code_x: u16,
    pub code_w: u16,
    /// Left edge of the editable side (split view: the right half).
    pub side_x: u16,
}

const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Write `data` to `path` atomically: temp file in the same directory, then
/// rename over the original. Keeps the original's permissions; follows
/// symlinks so the link itself survives.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    std::fs::create_dir_all(&dir)?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let tmp = dir.join(format!(".{name}.quickdiff-{}.tmp", std::process::id()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if let Ok(meta) = std::fs::metadata(&target) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

impl App {
    /// Why the current file can't be edited, if it can't.
    pub fn edit_block_reason(&mut self) -> Option<String> {
        let Some(path) = self.current_path() else {
            return Some("select a file to edit".into());
        };
        if let Some(r) = self.readonly_paths.get(&path) {
            return Some(r.clone());
        }
        let info = self.info(&path).cloned();
        if let Some(i) = &info {
            if i.submodule {
                return Some("submodule — can't edit".into());
            }
            if i.status == Status::Deleted && !self.buffers.contains_key(&path) {
                return Some("deleted file — can't edit".into());
            }
            if i.binary {
                return Some("binary file — can't edit".into());
            }
        }
        if !self.ensure_buffer(&path) {
            return Some("binary file — can't edit".into());
        }
        self.buffers[&path].readonly.clone()
    }

    /// Enter edit mode, at a (line, char col) or at the first editable line
    /// visible at the top.
    pub fn enter_edit(&mut self, at: Option<(usize, usize)>) -> bool {
        if let Some(r) = self.edit_block_reason() {
            self.show_toast(&r);
            return false;
        }
        self.ensure_view();
        let path = self.current_path().expect("file selected");
        let (line, col) = match at {
            Some(p) => p,
            None => (self.first_visible_line().unwrap_or(0), 0),
        };
        let b = self.buffers.get_mut(&path).expect("buffer");
        b.set_cursor_line_col(line, col);
        b.undo.break_group();
        self.editing = true;
        self.focus = Focus::Diff;
        if self.layout().narrow {
            self.overlay_open = false;
        }
        self.reveal_cursor = true;
        self.needs_render = true;
        true
    }

    /// First editable line at or below the top of the view.
    fn first_visible_line(&self) -> Option<usize> {
        let rows = &self.view.rows;
        (self.scroll_y..rows.len())
            .chain((0..self.scroll_y.min(rows.len())).rev())
            .find_map(|r| self.row_new_line(r))
    }

    /// The new (editable) line shown on row `r`, if any.
    pub fn row_new_line(&self, r: usize) -> Option<usize> {
        let Content::File { diff, deleted, .. } = &self.view.content else {
            return None;
        };
        if *deleted {
            return None;
        }
        match *self.view.rows.get(r)? {
            DRow::Line(i) | DRow::Split(_, Some(i)) => diff.ops[i].new_no.map(|n| n as usize - 1),
            DRow::EmptyLine => Some(0),
            _ => None,
        }
    }

    pub fn leave_edit_mode(&mut self) {
        if !self.editing {
            return;
        }
        self.editing = false;
        self.mouse_selecting = false;
        self.close_editor_popups();
        if let Some(b) = self.current_buffer_mut() {
            b.undo.break_group();
        }
        self.needs_render = true;
    }

    pub fn current_buffer_mut(&mut self) -> Option<&mut crate::editor::buffer::Buffer> {
        let p = self.current_path()?;
        self.buffers.get_mut(&p)
    }

    pub fn current_buffer(&self) -> Option<&crate::editor::buffer::Buffer> {
        let p = self.current_path()?;
        self.buffers.get(&p)
    }

    fn indent_unit(&self) -> Indent {
        let b = self.current_buffer();
        if let Some(i) = b.and_then(|b| b.indent) {
            return i;
        }
        let lang = b.map(|b| b.lang.clone()).unwrap_or_default();
        match self.cfg.indent_for(&lang) {
            None => Indent::Tabs,
            Some(n) => Indent::Spaces(n),
        }
    }

    /// After an edit: the diff, counts and LSP need refreshing.
    pub fn edited(&mut self) {
        self.mark_view_dirty();
        self.reveal_cursor = true;
        self.buffer_edited = true;
        self.needs_render = true;
        self.close_hover();
        self.completion_after_change();
    }

    fn moved(&mut self) {
        if let Some(b) = self.current_buffer_mut() {
            b.undo.break_group();
            // Never rest on the pseudo-line after a final newline: it has no
            // row in the diff.
            let n = b.line_count();
            if n > 0
                && b.cursor.anchor.is_none()
                && b.rope.len_lines() > n
                && b.rope.char_to_line(b.cursor.pos) >= n
            {
                b.cursor.pos = b.rope.line_to_char(n - 1) + b.line_len_chars(n - 1);
            }
        }
        self.reveal_cursor = true;
        self.needs_render = true;
        self.cursor_moved();
    }

    /// Visible new lines in display order.
    fn visible_lines(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.view.rows.len())
            .filter_map(|r| self.row_new_line(r))
            .collect();
        v.dedup();
        v
    }

    /// Move to an adjacent visible line, keeping the goal column. `−` rows
    /// and hidden lines are skipped.
    fn move_vertical(&mut self, delta: isize, extend: bool) {
        let lines = self.visible_lines();
        let tab = self.cfg.tab_width;
        let Some(b) = self.current_buffer_mut() else {
            return;
        };
        let (line, col) = b.cursor_line_col();
        let text = cursor::line_text(&b.rope, line);
        let goal = b
            .cursor
            .goal
            .unwrap_or_else(|| cursor::char_to_display(&text, col, tab));
        let idx = lines
            .iter()
            .position(|&l| l == line)
            .unwrap_or_else(|| lines.iter().position(|&l| l > line).unwrap_or(lines.len()));
        let target = (idx as isize + delta).clamp(0, lines.len() as isize - 1);
        let Some(&tl) = lines.get(target as usize) else {
            return;
        };
        let ttext = cursor::line_text(&b.rope, tl);
        let tcol = cursor::display_to_char(&ttext, goal, tab);
        let pos = b.rope.line_to_char(tl) + tcol;
        b.cursor.move_to(pos, extend);
        b.cursor.goal = Some(goal);
    }

    fn move_to(&mut self, f: impl Fn(&ropey::Rope, usize) -> usize, extend: bool) {
        if let Some(b) = self.current_buffer_mut() {
            let p = f(&b.rope, b.cursor.pos);
            b.cursor.move_to(p, extend);
            b.cursor.goal = None;
        }
    }

    /// Copy text to the clipboard: OSC 52 first, arboard as the fallback,
    /// plus an internal register.
    pub fn copy_text(&mut self, text: String) {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
        self.osc_out.push(format!("\x1b]52;c;{b64}\x07"));
        if let Some(cb) = self.system_clipboard() {
            let _ = cb.set_text(text.clone());
        }
        self.clipboard = text;
    }

    fn system_clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.arboard.is_none() && !self.arboard_failed {
            let has_display = std::env::var("DISPLAY").is_ok_and(|d| !d.is_empty())
                || std::env::var("WAYLAND_DISPLAY").is_ok_and(|d| !d.is_empty());
            match has_display.then(arboard::Clipboard::new) {
                Some(Ok(c)) => self.arboard = Some(c),
                _ => self.arboard_failed = true,
            }
        }
        self.arboard.as_mut()
    }

    fn paste_text(&mut self) -> String {
        let internal = self.clipboard.clone();
        self.system_clipboard()
            .and_then(|c| c.get_text().ok())
            .filter(|t| !t.is_empty())
            .unwrap_or(internal)
    }

    pub fn insert_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if let Some(b) = self.current_buffer_mut() {
            b.insert_text(&text, EditKind::Other);
            b.undo.break_group();
        }
        self.edited();
    }

    /// Keys in edit mode. Returns false when the key isn't handled here.
    pub fn on_edit_key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        if self.on_popup_key(k) {
            return true;
        }
        let page = self.diff_rows_height().max(2) as isize - 1;
        match k.code {
            KeyCode::Esc => self.leave_edit_mode(),
            KeyCode::Left if alt => {
                self.leave_edit_mode();
                self.focus_tree();
            }
            KeyCode::Right if alt => {}
            KeyCode::Left if ctrl => {
                self.move_to(cursor::word_left, shift);
                self.moved();
            }
            KeyCode::Right if ctrl => {
                self.move_to(cursor::word_right, shift);
                self.moved();
            }
            KeyCode::Left => {
                if let Some(b) = self.current_buffer_mut() {
                    let p = match b.cursor.selection() {
                        Some((a, _)) if !shift => a,
                        _ => cursor::prev_grapheme(&b.rope, b.cursor.pos),
                    };
                    b.cursor.move_to(p, shift);
                    b.cursor.goal = None;
                }
                self.moved();
            }
            KeyCode::Right => {
                if let Some(b) = self.current_buffer_mut() {
                    let p = match b.cursor.selection() {
                        Some((_, e)) if !shift => e,
                        _ => cursor::next_grapheme(&b.rope, b.cursor.pos),
                    };
                    b.cursor.move_to(p, shift);
                    b.cursor.goal = None;
                }
                self.moved();
            }
            KeyCode::Up => {
                self.move_vertical(-1, shift);
                self.moved();
            }
            KeyCode::Down => {
                self.move_vertical(1, shift);
                self.moved();
            }
            KeyCode::PageUp => {
                self.move_vertical(-page, shift);
                self.moved();
            }
            KeyCode::PageDown => {
                self.move_vertical(page, shift);
                self.moved();
            }
            KeyCode::Home if ctrl => {
                self.move_to(|_, _| 0, shift);
                self.moved();
            }
            KeyCode::End if ctrl => {
                self.move_to(|r, _| r.len_chars(), shift);
                self.moved();
            }
            KeyCode::Home => {
                self.move_to(cursor::smart_home, shift);
                self.moved();
            }
            KeyCode::End => {
                self.move_to(cursor::line_end, shift);
                self.moved();
            }
            KeyCode::Char('a') if ctrl => {
                if let Some(b) = self.current_buffer_mut() {
                    b.select_all();
                }
                self.moved();
            }
            KeyCode::Char('c') if ctrl => {
                if let Some(t) = self.copy_source(false) {
                    self.copy_text(t);
                }
            }
            KeyCode::Char('x') if ctrl => {
                if let Some(t) = self.copy_source(true) {
                    self.copy_text(t);
                    self.edited();
                }
            }
            KeyCode::Char('v') if ctrl => {
                let t = self.paste_text();
                if !t.is_empty() {
                    self.insert_paste(&t);
                }
            }
            KeyCode::Char('z') | KeyCode::Char('Z')
                if ctrl && (shift || k.code == KeyCode::Char('Z')) =>
            {
                self.redo();
            }
            KeyCode::Char('z') if ctrl => self.undo(),
            KeyCode::Char('y') if ctrl => self.redo(),
            KeyCode::Char('s') if ctrl => {
                if let Some(p) = self.current_path() {
                    self.save(&p);
                }
            }
            KeyCode::Backspace if ctrl || alt => {
                if let Some(b) = self.current_buffer_mut() {
                    b.delete_word_left();
                }
                self.edited();
            }
            KeyCode::Char('h') if ctrl => {
                if let Some(b) = self.current_buffer_mut() {
                    b.delete_word_left();
                }
                self.edited();
            }
            KeyCode::Char('w') if ctrl => {
                if let Some(b) = self.current_buffer_mut() {
                    b.delete_word_left();
                }
                self.edited();
            }
            KeyCode::Backspace => {
                if let Some(b) = self.current_buffer_mut() {
                    b.backspace();
                }
                self.edited();
            }
            KeyCode::Delete => {
                if let Some(b) = self.current_buffer_mut() {
                    b.delete_forward();
                }
                self.edited();
            }
            KeyCode::Enter => {
                if let Some(b) = self.current_buffer_mut() {
                    b.newline();
                }
                self.edited();
            }
            KeyCode::Tab => {
                if self.snippet_next() {
                    return true;
                }
                let u = self.indent_unit();
                if let Some(b) = self.current_buffer_mut() {
                    b.indent(u);
                }
                self.edited();
            }
            KeyCode::BackTab => {
                let u = self.indent_unit();
                if let Some(b) = self.current_buffer_mut() {
                    b.dedent(u);
                }
                self.edited();
            }
            KeyCode::Char(c) if !ctrl || alt => {
                if alt && !ctrl {
                    return true; // Alt+letter: nothing bound
                }
                if let Some(b) = self.current_buffer_mut() {
                    b.insert_text(&c.to_string(), EditKind::Type);
                }
                self.edited();
                self.typed(c);
            }
            _ => return self.on_edit_key_lsp(k),
        }
        true
    }

    /// Text for copy (or cut, which also deletes it): the selection, or the
    /// current line.
    fn copy_source(&mut self, cut: bool) -> Option<String> {
        let b = self.current_buffer_mut()?;
        let (a, e) = b
            .cursor
            .selection()
            .unwrap_or_else(|| b.current_line_range());
        let text = b.rope.slice(a..e).to_string();
        if cut && a < e {
            b.cursor = Cursor::at(a);
            b.replace(a, e, "", EditKind::Other);
        }
        Some(text)
    }

    fn undo(&mut self) {
        if let Some(b) = self.current_buffer_mut()
            && b.undo()
        {
            self.edited();
        }
    }

    fn redo(&mut self) {
        if let Some(b) = self.current_buffer_mut()
            && b.redo()
        {
            self.edited();
        }
    }

    /// Save a buffer atomically, keeping permissions and line endings.
    pub fn save(&mut self, path: &str) -> bool {
        let Some(b) = self.buffers.get(path) else {
            return false;
        };
        let data = b.file_text();
        match write_atomic(&self.root.join(path), data.as_bytes()) {
            Ok(()) => {
                let b = self.buffers.get_mut(path).expect("buffer");
                tracing::debug!("saved {}", b.path);
                b.disk_text = b.rope.to_string();
                b.dirty = false;
                b.conflict = false;
                self.work_hash.insert(
                    path.to_string(),
                    crate::live::content_hash(Some(data.as_bytes())),
                );
                let info =
                    status::file_info(&self.repo, self.head_tree, path, Some(data.as_bytes()));
                self.set_info(path, info);
                self.after_save(path);
                self.needs_render = true;
                true
            }
            Err(e) => {
                self.show_toast(&format!("save failed: {e}"));
                false
            }
        }
    }

    /// Store a file's status, rebuilding the tree when it appears.
    pub fn set_info(&mut self, path: &str, info: status::FileInfo) {
        let new = !self.files.contains_key(path);
        let old = self.files.insert(path.to_string(), info.clone());
        if new {
            self.rebuild_tree();
            self.refresh_visible();
        } else if old.map(|o| o.status) != Some(info.status) {
            self.recount_changes();
            self.refresh_visible();
        }
    }

    pub fn dirty_count(&self) -> usize {
        self.buffers.values().filter(|b| b.dirty).count()
    }

    /// `q` / Ctrl+C: ask first when there are unsaved buffers.
    pub fn request_quit(&mut self) {
        let n = self.dirty_count();
        if n == 0 {
            self.quit = true;
        } else {
            self.dialog = Some(Dialog::Quit(n));
        }
    }

    /// Dialog and conflict-banner keys. Returns true when consumed.
    pub fn on_modal_key(&mut self, k: KeyEvent) -> bool {
        if let Some(Dialog::Delete { path, is_dir, .. }) = self.dialog.clone() {
            match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.dialog = None;
                    self.delete_path(&path, is_dir);
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.dialog = None,
                _ => {}
            }
            return true;
        }
        if let Some(Dialog::Quit(_)) = self.dialog {
            match k.code {
                KeyCode::Char('s') | KeyCode::Char('S') => {
                    self.dialog = None;
                    let dirty: Vec<String> = self
                        .buffers
                        .iter()
                        .filter(|(_, b)| b.dirty)
                        .map(|(p, _)| p.clone())
                        .collect();
                    let ok = dirty.iter().all(|p| self.save(p));
                    if ok {
                        self.quit = true;
                    }
                }
                KeyCode::Char('d') | KeyCode::Char('D') => {
                    self.dialog = None;
                    self.quit = true;
                }
                KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Esc => self.dialog = None,
                _ => {}
            }
            return true;
        }
        if self.editing {
            return self.on_edit_key(k);
        }
        if self.conflict_banner() && k.modifiers.is_empty() {
            match k.code {
                KeyCode::Char('r') => {
                    self.reload_current();
                    return true;
                }
                KeyCode::Char('k') => {
                    self.keep_mine();
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// Banner `[r]eload`: take the disk version, dropping unsaved edits.
    fn reload_current(&mut self) {
        let Some(path) = self.current_path() else {
            return;
        };
        match status::read_work(&self.root, &path) {
            Some(bytes) if !status::is_binary(&bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if let Some(b) = self.buffers.get_mut(&path) {
                    b.reload(&text);
                }
                self.work_hash
                    .insert(path.clone(), crate::live::content_hash(Some(&bytes)));
                let info = status::file_info(&self.repo, self.head_tree, &path, Some(&bytes));
                self.set_info(&path, info);
            }
            _ => {
                self.buffers.remove(&path);
                let info = status::file_info(&self.repo, self.head_tree, &path, None);
                self.set_info(&path, info);
            }
        }
        self.buffer_edited = true;
        self.mark_view_dirty();
    }

    /// Banner `[k]eep mine`: keep the buffer; the next save overwrites.
    fn keep_mine(&mut self) {
        let Some(path) = self.current_path() else {
            return;
        };
        let disk = status::read_work(&self.root, &path);
        if let Some(b) = self.buffers.get_mut(&path) {
            b.conflict = false;
            if let Some(bytes) = &disk {
                let t = String::from_utf8_lossy(bytes);
                b.disk_text = crate::editor::buffer::normalize(
                    &t,
                    crate::editor::buffer::LineEnding::detect(&t),
                );
            }
            b.dirty = b.rope != b.disk_text.as_str();
        }
        self.needs_render = true;
    }

    /// Diff-pane keys in read mode that the editor adds: `e`, `Enter`.
    pub fn on_diff_key_extra(&mut self, k: KeyEvent) {
        if k.modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        if matches!(k.code, KeyCode::Char('e') | KeyCode::Enter) {
            self.enter_edit(None);
        }
    }

    // ------------------------------------------------------------------
    // Mouse
    // ------------------------------------------------------------------

    /// (line, char col) under a screen cell of the diff pane, snapping to the
    /// nearest editable row.
    pub fn pos_at(&self, x: u16, y: u16) -> Option<(usize, usize)> {
        let g = self.geom?;
        if y < g.body_y || x < g.side_x {
            return None;
        }
        let row = self.scroll_y + (y - g.body_y).min(g.body_h.saturating_sub(1)) as usize;
        let rows = self.view.rows.len();
        let line = (row..rows)
            .find_map(|r| self.row_new_line(r))
            .or_else(|| (0..row.min(rows)).rev().find_map(|r| self.row_new_line(r)))?;
        let b = self.current_buffer()?;
        let text = cursor::line_text(&b.rope, line);
        let dcol = (x.saturating_sub(g.code_x)) as usize + self.scroll_x;
        Some((
            line,
            cursor::display_to_char(&text, dcol, self.cfg.tab_width),
        ))
    }

    pub fn click_diff(&mut self, x: u16, y: u16, m: KeyModifiers) {
        self.focus = Focus::Diff;
        let Some((line, col)) = self.pos_at(x, y) else {
            return;
        };
        if m.contains(KeyModifiers::CONTROL) {
            if self.enter_edit(Some((line, col))) {
                self.goto_definition();
            }
            return;
        }
        // Count clicks on the same cell (double = word, triple = line).
        let now = Instant::now();
        let count = match self.last_click {
            Some((t, lx, ly, n)) if now.duration_since(t) < DOUBLE_CLICK && lx == x && ly == y => {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((now, x, y, count));
        if !self.editing && !self.enter_edit(Some((line, col))) {
            return;
        }
        if let Some(b) = self.current_buffer_mut() {
            b.undo.break_group();
            let pos = b.rope.line_to_char(line) + col;
            match count {
                2 => {
                    let (a, e) = cursor::word_at(&b.rope, pos);
                    b.cursor = Cursor {
                        pos: e,
                        anchor: Some(a),
                        goal: None,
                    };
                }
                3 => {
                    let (a, e) = b.current_line_range_at(pos);
                    b.cursor = Cursor {
                        pos: e,
                        anchor: Some(a),
                        goal: None,
                    };
                }
                _ => {
                    b.cursor = Cursor::at(pos);
                }
            }
        }
        self.mouse_selecting = true;
        self.moved();
    }

    pub fn drag_diff(&mut self, x: u16, y: u16) {
        if !self.editing || !self.mouse_selecting {
            return;
        }
        let Some((line, col)) = self.pos_at(x, y) else {
            return;
        };
        if let Some(b) = self.current_buffer_mut() {
            let pos = b.rope.line_to_char(line) + col;
            b.cursor.move_to(pos, true);
            b.cursor.goal = None;
        }
        self.reveal_cursor = true;
        self.needs_render = true;
    }

    pub fn mouse_up(&mut self) {
        self.mouse_selecting = false;
    }

    /// Scroll so the cursor is visible (called after the view is rebuilt).
    pub fn reveal_cursor_now(&mut self) {
        if !std::mem::take(&mut self.reveal_cursor) || !self.editing {
            return;
        }
        let tab = self.cfg.tab_width;
        let Some(b) = self.current_buffer() else {
            return;
        };
        let (line, col) = b.cursor_line_col();
        let dcol = cursor::char_to_display(&cursor::line_text(&b.rope, line), col, tab);
        let Some(&row) = self.view.new_rows.get(line) else {
            return;
        };
        if row == usize::MAX {
            return;
        }
        let h = self.diff_rows_height().max(1);
        if row < self.scroll_y {
            self.scroll_y = row;
        } else if row >= self.scroll_y + h {
            self.scroll_y = row + 1 - h;
        }
        let w = self.geom.map(|g| g.code_w as usize).unwrap_or(40).max(1);
        if dcol < self.scroll_x {
            self.scroll_x = dcol;
        } else if dcol >= self.scroll_x + w {
            self.scroll_x = dcol + 1 - w;
        }
    }

    /// Screen position of the editor cursor, if it's in view.
    pub fn cursor_screen(&self) -> Option<(u16, u16)> {
        if !self.editing {
            return None;
        }
        let g = self.geom?;
        let b = self.current_buffer()?;
        let (line, col) = b.cursor_line_col();
        let row = *self.view.new_rows.get(line)?;
        if row == usize::MAX || row < self.scroll_y {
            return None;
        }
        let r = (row - self.scroll_y) as u16;
        if r >= g.body_h {
            return None;
        }
        let dcol =
            cursor::char_to_display(&cursor::line_text(&b.rope, line), col, self.cfg.tab_width);
        if dcol < self.scroll_x || dcol - self.scroll_x >= g.code_w as usize {
            return None;
        }
        Some((g.code_x + (dcol - self.scroll_x) as u16, g.body_y + r))
    }
}

impl crate::editor::buffer::Buffer {
    /// The line containing `pos`, including its newline.
    pub fn current_line_range_at(&self, pos: usize) -> (usize, usize) {
        let line = self.rope.char_to_line(pos.min(self.rope.len_chars()));
        let a = self.rope.line_to_char(line);
        let b = if line + 1 < self.rope.len_lines() {
            self.rope.line_to_char(line + 1)
        } else {
            self.rope.len_chars()
        };
        (a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn atomic_write_keeps_permissions_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("run.sh");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        write_atomic(&p, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        let link = d.path().join("link.sh");
        std::os::unix::fs::symlink(&p, &link).unwrap();
        write_atomic(&link, b"via link").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "via link");
        // no temp files left behind
        let n = std::fs::read_dir(d.path()).unwrap().count();
        assert_eq!(n, 2);
    }
}
