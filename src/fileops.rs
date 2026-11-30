//! File operations from the tree: new file, new folder, rename, delete.
//!
//! Started from the right-click context menu, or with F2 (rename), Ctrl+N
//! (new file) and Ctrl+Shift+N (new folder). Names are typed into a small
//! prompt; deleting asks for confirmation.

use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use serde_json::json;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};
use crate::edit::Dialog;
use crate::filetree::{NodeId, ROOT};
use crate::git::status;
use crate::hover::OUTSIDE;
use crate::lsp::convert::path_to_uri;

/// What the name prompt is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptKind {
    /// Create a file in this directory ("" = repo root).
    NewFile(String),
    NewFolder(String),
    /// Rename this path.
    Rename(String),
}

/// The one-line name prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
    /// Cursor as a char index into `text`.
    pub cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    NewFile,
    NewFolder,
    Rename,
    Delete,
}

impl MenuItem {
    pub fn label(self) -> &'static str {
        match self {
            MenuItem::NewFile => "New file",
            MenuItem::NewFolder => "New folder",
            MenuItem::Rename => "Rename",
            MenuItem::Delete => "Delete",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            MenuItem::NewFile => "Ctrl+N",
            MenuItem::NewFolder => "Ctrl+Shift+N",
            MenuItem::Rename => "F2",
            MenuItem::Delete => "",
        }
    }
}

/// The right-click context menu.
#[derive(Debug, Clone)]
pub struct Menu {
    /// The node it's for (`ROOT` for the empty area below the tree).
    pub node: NodeId,
    pub items: Vec<MenuItem>,
    pub selected: usize,
    pub at: (u16, u16),
    /// Screen rect of the item rows (for clicks).
    pub rows: Option<Rect>,
}

/// Validate a typed name; `allow_slash` lets new files/folders create
/// intermediate directories.
pub fn check_name(name: &str, allow_slash: bool) -> Result<String, String> {
    let n = name.trim().trim_matches('/');
    if n.is_empty() {
        return Err("name can't be empty".into());
    }
    if !allow_slash && n.contains('/') {
        return Err("name can't contain /".into());
    }
    if n.split('/')
        .any(|c| c.is_empty() || c == "." || c == ".." || c == ".git")
    {
        return Err(format!("invalid name: {n}"));
    }
    Ok(n.to_string())
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn parent_of(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default()
}

impl App {
    fn node_path(&self, id: NodeId) -> String {
        self.tree.nodes[id].path.clone()
    }

    /// Whether file operations are allowed on `path`.
    fn ops_allowed(&mut self, path: &str) -> bool {
        if path == OUTSIDE || path.starts_with(&format!("{OUTSIDE}/")) {
            self.show_toast("files outside the repo can't be changed here");
            return false;
        }
        true
    }

    /// The directory new files go into: the selected folder, or the selected
    /// file's folder.
    fn target_dir(&self) -> String {
        match self.selected {
            Some(id) if self.tree.nodes[id].is_dir => self.node_path(id),
            Some(id) => parent_of(&self.node_path(id)),
            None => String::new(),
        }
    }

    pub fn start_new(&mut self, folder: bool, dir: Option<String>) {
        let dir = dir.unwrap_or_else(|| self.target_dir());
        if !self.ops_allowed(&dir) {
            return;
        }
        self.leave_edit_mode();
        self.prompt = Some(Prompt {
            kind: if folder {
                PromptKind::NewFolder(dir)
            } else {
                PromptKind::NewFile(dir)
            },
            text: String::new(),
            cursor: 0,
        });
        self.needs_render = true;
    }

    pub fn start_rename(&mut self, id: Option<NodeId>) {
        let Some(id) = id.or(self.selected).filter(|&i| i != ROOT) else {
            return;
        };
        let path = self.node_path(id);
        if !self.ops_allowed(&path) {
            return;
        }
        self.leave_edit_mode();
        let name = self.tree.nodes[id].name.clone();
        // Start with the current name, cursor at the end.
        let cursor = name.chars().count();
        self.prompt = Some(Prompt {
            kind: PromptKind::Rename(path),
            text: name,
            cursor,
        });
        self.needs_render = true;
    }

    pub fn start_delete(&mut self, id: Option<NodeId>) {
        let Some(id) = id.or(self.selected).filter(|&i| i != ROOT) else {
            return;
        };
        let path = self.node_path(id);
        if !self.ops_allowed(&path) {
            return;
        }
        self.leave_edit_mode();
        let is_dir = self.tree.nodes[id].is_dir;
        let files = if is_dir {
            self.tree.files_under(id).len()
        } else {
            1
        };
        self.dialog = Some(Dialog::Delete {
            path,
            is_dir,
            files,
        });
        self.needs_render = true;
    }

    /// Keys while the name prompt is open. Always consumes the key.
    pub fn on_prompt_key(&mut self, k: KeyEvent) {
        let Some(p) = self.prompt.as_mut() else {
            return;
        };
        let len = p.text.chars().count();
        let byte = |t: &str, c: usize| t.char_indices().nth(c).map(|(b, _)| b).unwrap_or(t.len());
        match k.code {
            KeyCode::Esc => self.prompt = None,
            KeyCode::Enter => self.commit_prompt(),
            KeyCode::Left => p.cursor = p.cursor.saturating_sub(1),
            KeyCode::Right => p.cursor = (p.cursor + 1).min(len),
            KeyCode::Home => p.cursor = 0,
            KeyCode::End => p.cursor = len,
            KeyCode::Backspace if p.cursor > 0 => {
                let b = byte(&p.text, p.cursor - 1);
                p.text.remove(b);
                p.cursor -= 1;
            }
            KeyCode::Delete if p.cursor < len => {
                let b = byte(&p.text, p.cursor);
                p.text.remove(b);
            }
            KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                p.text.clear();
                p.cursor = 0;
            }
            KeyCode::Char(c)
                if !k
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                let b = byte(&p.text, p.cursor);
                p.text.insert(b, c);
                p.cursor += 1;
            }
            _ => {}
        }
        self.needs_render = true;
    }

    /// Paste into the prompt (bracketed paste).
    pub fn prompt_paste(&mut self, s: &str) {
        let Some(p) = self.prompt.as_mut() else {
            return;
        };
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        let b = p
            .text
            .char_indices()
            .nth(p.cursor)
            .map(|(b, _)| b)
            .unwrap_or(p.text.len());
        p.text.insert_str(b, &s);
        p.cursor += s.chars().count();
        self.needs_render = true;
    }

    fn commit_prompt(&mut self) {
        let Some(p) = self.prompt.take() else { return };
        let res = match &p.kind {
            PromptKind::NewFile(dir) => self.create(dir, &p.text, false),
            PromptKind::NewFolder(dir) => self.create(dir, &p.text, true),
            PromptKind::Rename(path) => self.rename(path, &p.text),
        };
        if let Err(e) = res {
            self.show_toast(&e);
            // Keep the prompt open so the name can be fixed.
            self.prompt = Some(p);
        }
    }

    fn create(&mut self, dir: &str, name: &str, folder: bool) -> Result<(), String> {
        let name = check_name(name, true)?;
        let rel = join(dir, &name);
        let abs = self.root.join(&rel);
        if std::fs::symlink_metadata(&abs).is_ok() {
            return Err(format!("{rel} already exists"));
        }
        if folder {
            std::fs::create_dir_all(&abs).map_err(|e| format!("can't create {rel}: {e}"))?;
            self.extra_dirs.insert(rel.clone());
            self.after_fs_op(Some(&rel));
            self.show_toast(&format!("created {rel}/"));
        } else {
            if let Some(parent) = abs.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("can't create {rel}: {e}"))?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&abs)
                .map_err(|e| format!("can't create {rel}: {e}"))?;
            self.after_fs_op(Some(&rel));
            // Start typing in the new file right away.
            if self.enter_edit(Some((0, 0))) {
                self.focus = Focus::Diff;
            }
        }
        Ok(())
    }

    fn rename(&mut self, old: &str, name: &str) -> Result<(), String> {
        let name = check_name(name, false)?;
        let new = join(&parent_of(old), &name);
        if new == old {
            return Ok(());
        }
        let (a, b) = (self.root.join(old), self.root.join(&new));
        if std::fs::symlink_metadata(&b).is_ok() && !same_file_case_only(&a, &b) {
            return Err(format!("{new} already exists"));
        }
        std::fs::rename(&a, &b).map_err(|e| format!("can't rename {old}: {e}"))?;
        self.move_buffers(old, &new);
        let moved: Vec<String> = self
            .extra_dirs
            .iter()
            .filter(|d| *d == old || d.starts_with(&format!("{old}/")))
            .cloned()
            .collect();
        for d in moved {
            self.extra_dirs.remove(&d);
            self.extra_dirs.insert(format!("{new}{}", &d[old.len()..]));
        }
        self.after_fs_op(Some(&new));
        self.show_toast(&format!("renamed to {new}"));
        Ok(())
    }

    /// Confirmed delete.
    pub fn delete_path(&mut self, path: &str, is_dir: bool) {
        let abs = self.root.join(path);
        let res = if is_dir {
            std::fs::remove_dir_all(&abs)
        } else {
            std::fs::remove_file(&abs)
        };
        match res {
            Ok(()) => {
                self.drop_buffers(path);
                self.extra_dirs
                    .retain(|d| d != path && !d.starts_with(&format!("{path}/")));
                self.after_fs_op(None);
                self.show_toast(&format!("deleted {path}{}", if is_dir { "/" } else { "" }));
            }
            Err(e) => self.show_toast(&format!("can't delete {path}: {e}")),
        }
    }

    fn under(p: &str, base: &str) -> bool {
        p == base || p.starts_with(&format!("{base}/"))
    }

    /// Tell the language server a document went away.
    fn lsp_close(&mut self, path: &str) {
        if let Some(i) = self.lsp.docs.remove(path) {
            let s = &self.lsp.reg.servers[i];
            if s.initialized && self.buffers.get(path).is_some_and(|b| b.lsp_open) {
                let uri = path_to_uri(&self.root.join(path));
                s.notify(
                    "textDocument/didClose",
                    json!({"textDocument": {"uri": uri}}),
                );
            }
        }
        self.lsp.none.remove(path);
        self.lsp.diags.remove(path);
    }

    /// Re-key open buffers (and caches) after a rename; unsaved edits move
    /// with the file.
    fn move_buffers(&mut self, old: &str, new: &str) {
        let keys: Vec<String> = self
            .buffers
            .keys()
            .filter(|p| Self::under(p, old))
            .cloned()
            .collect();
        for k in keys {
            self.lsp_close(&k);
            let nk = format!("{new}{}", &k[old.len()..]);
            if let Some(mut b) = self.buffers.remove(&k) {
                b.path = nk.clone();
                b.lsp_open = false;
                b.lsp_changes.clear();
                // A renamed file has no HEAD version under its new name.
                let head = self.head_text(&nk);
                b.set_head(head.as_deref());
                b.rev += 1;
                self.buffers.insert(nk, b);
            }
            self.heads.remove(&k);
            self.work_hash.remove(&k);
        }
    }

    fn drop_buffers(&mut self, base: &str) {
        let keys: Vec<String> = self
            .buffers
            .keys()
            .filter(|p| Self::under(p, base))
            .cloned()
            .collect();
        for k in keys {
            self.lsp_close(&k);
            self.buffers.remove(&k);
            self.work_hash.remove(&k);
        }
    }

    /// Refresh statuses and the tree after a file operation, then select
    /// `select` (revealing it).
    fn after_fs_op(&mut self, select: Option<&str>) {
        let r = status::scan(&self.root).map_err(|e| e.to_string());
        self.apply_scan(r);
        self.extra_dirs.retain(|d| self.root.join(d).is_dir());
        self.rebuild_tree();
        if let Some(p) = select
            && let Some(id) = self.tree.get(p)
        {
            self.pinned = Some(p.to_string());
            self.reveal(id);
        }
        self.refresh_visible();
        self.ensure_selection_visible();
        self.mark_view_dirty();
        self.needs_render = true;
    }

    // ------------------------------------------------------------------
    // Context menu
    // ------------------------------------------------------------------

    pub fn open_menu(&mut self, node: NodeId, x: u16, y: u16) {
        self.leave_edit_mode();
        let items = if node == ROOT {
            vec![MenuItem::NewFile, MenuItem::NewFolder]
        } else if self.tree.nodes[node].is_dir {
            vec![
                MenuItem::NewFile,
                MenuItem::NewFolder,
                MenuItem::Rename,
                MenuItem::Delete,
            ]
        } else {
            vec![MenuItem::Rename, MenuItem::Delete]
        };
        self.menu = Some(Menu {
            node,
            items,
            selected: 0,
            at: (x, y),
            rows: None,
        });
        self.needs_render = true;
    }

    fn run_menu_item(&mut self, node: NodeId, item: MenuItem) {
        self.menu = None;
        let dir = if node == ROOT {
            String::new()
        } else {
            self.node_path(node)
        };
        match item {
            MenuItem::NewFile => self.start_new(false, Some(dir)),
            MenuItem::NewFolder => self.start_new(true, Some(dir)),
            MenuItem::Rename => self.start_rename(Some(node)),
            MenuItem::Delete => self.start_delete(Some(node)),
        }
    }

    /// Keys while the context menu is open. Always consumes the key.
    pub fn on_menu_key(&mut self, k: KeyEvent) {
        let Some(m) = self.menu.as_mut() else { return };
        let n = m.items.len();
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => m.selected = (m.selected + n - 1) % n,
            KeyCode::Down | KeyCode::Char('j') => m.selected = (m.selected + 1) % n,
            KeyCode::Enter | KeyCode::Char(' ') => {
                let (node, item) = (m.node, m.items[m.selected]);
                self.run_menu_item(node, item);
            }
            _ => self.menu = None,
        }
        self.needs_render = true;
    }

    /// A left click while the menu is open: run the clicked item, or close
    /// the menu. Returns true (the click is consumed either way).
    pub fn menu_click(&mut self, x: u16, y: u16) -> bool {
        let Some(m) = self.menu.clone() else {
            return false;
        };
        if let Some(r) = m.rows
            && x >= r.x
            && x < r.right()
            && y >= r.y
            && y < r.bottom()
        {
            let i = (y - r.y) as usize;
            if let Some(&item) = m.items.get(i) {
                self.run_menu_item(m.node, item);
                return true;
            }
        }
        self.menu = None;
        self.needs_render = true;
        true
    }

    pub fn render_menu(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(m) = self.menu.clone() else { return };
        let t = self.theme.clone();
        let lw = m.items.iter().map(|i| i.label().width()).max().unwrap_or(0) as u16;
        let kw = m.items.iter().map(|i| i.key().width()).max().unwrap_or(0) as u16;
        let w = (lw + 3 + kw + 4).min(area.width);
        let h = m.items.len() as u16 + 2;
        let bottom = area.height.saturating_sub(2);
        let x = m.at.0.min(area.width.saturating_sub(w));
        let y = if m.at.1 + h <= bottom {
            m.at.1
        } else {
            m.at.1.saturating_sub(h)
        };
        let rect = Rect::new(x, y, w, h);
        let inner = crate::ui::popup::frame(buf, rect, &t);
        for (i, item) in m.items.iter().enumerate() {
            let ry = inner.y + i as u16;
            let bg = if i == m.selected {
                t.accent_900
            } else {
                t.surface
            };
            crate::ui::set_bg(
                buf,
                Rect::new(rect.x + 1, ry, rect.width.saturating_sub(2), 1),
                bg,
            );
            let fg = if *item == MenuItem::Delete {
                t.del
            } else {
                t.text
            };
            crate::ui::put(
                buf,
                inner.x,
                ry,
                item.label(),
                Style::default().fg(fg).bg(bg),
                inner.right(),
            );
            let kx = inner.right().saturating_sub(item.key().width() as u16);
            crate::ui::put(
                buf,
                kx,
                ry,
                item.key(),
                Style::default().fg(t.dim).bg(bg),
                inner.right(),
            );
        }
        if let Some(mm) = self.menu.as_mut() {
            mm.rows = Some(Rect::new(rect.x, inner.y, rect.width, m.items.len() as u16));
        }
    }

    /// The name prompt: title, then the text with a cursor. Returns where
    /// the terminal cursor should go.
    pub fn render_prompt(&mut self, buf: &mut TBuf, area: Rect) -> Option<(u16, u16)> {
        let p = self.prompt.clone()?;
        let t = self.theme.clone();
        let show = |d: &str| {
            if d.is_empty() {
                "the repo root".to_string()
            } else {
                format!("{d}/")
            }
        };
        let title = match &p.kind {
            PromptKind::NewFile(d) => format!("New file in {}", show(d)),
            PromptKind::NewFolder(d) => format!("New folder in {}", show(d)),
            PromptKind::Rename(path) => format!("Rename {path}"),
        };
        let w = (title.width().max(p.text.width() + 1).max(40) as u16 + 4)
            .min(area.width.saturating_sub(2));
        let h = 5u16;
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height.saturating_sub(2).saturating_sub(h) / 3;
        let inner = crate::ui::popup::frame(buf, Rect::new(x, y, w, h), &t);
        if inner.height < 3 {
            return None;
        }
        crate::ui::put_trunc(
            buf,
            inner.x,
            inner.y,
            &title,
            Style::default()
                .fg(t.accent)
                .bg(t.surface)
                .add_modifier(Modifier::BOLD),
            inner.width,
        );
        // The input line, scrolled so the cursor stays visible.
        let fy = inner.y + 1;
        crate::ui::set_bg(buf, Rect::new(inner.x, fy, inner.width, 1), t.bg);
        let before: String = p.text.chars().take(p.cursor).collect();
        let cw = before.width() as u16;
        let skip = cw.saturating_sub(inner.width.saturating_sub(1));
        let mut col = 0u16;
        for ch in p.text.chars() {
            let s = ch.to_string();
            let cwid = s.width() as u16;
            if col >= skip && col - skip + cwid <= inner.width {
                crate::ui::put(
                    buf,
                    inner.x + col - skip,
                    fy,
                    &s,
                    Style::default().fg(t.text).bg(t.bg),
                    inner.right(),
                );
            }
            col += cwid;
        }
        crate::ui::put(
            buf,
            inner.x,
            inner.y + 2,
            "Enter to confirm · Esc to cancel",
            Style::default().fg(t.dim).bg(t.surface),
            inner.right(),
        );
        Some((inner.x + cw - skip, fy))
    }
}

/// Renaming `a` to `b` where they differ only in letter case (on a
/// case-insensitive filesystem both "exist").
fn same_file_case_only(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(check_name(" a.go ", false).unwrap(), "a.go");
        assert_eq!(check_name("pkg/a.go", true).unwrap(), "pkg/a.go");
        assert!(check_name("pkg/a.go", false).is_err());
        assert!(check_name("", true).is_err());
        assert!(check_name("../x", true).is_err());
        assert!(check_name("a//b", true).is_err());
        assert!(check_name(".git", true).is_err());
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("d", "a"), "d/a");
        assert_eq!(parent_of("d/e/f"), "d/e");
        assert_eq!(parent_of("f"), "");
    }
}
