//! Hover and go to definition (milestone 7), with the jump stack.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::Style;
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::completion::{Timer, markdown_lines};
use crate::editor::cursor;
use crate::lsp::convert::{char_to_lsp_col, lsp_col_to_char, path_to_uri, uri_to_path};
use crate::lsp::registry::Pending;

pub const HOVER_DELAY: Duration = Duration::from_millis(500);
pub const DIAG_HOVER_DELAY: Duration = Duration::from_millis(400);
pub const HOVER_W: u16 = 60;
pub const HOVER_H: u16 = 15;
/// Tree folder that holds files opened from outside the repo.
pub const OUTSIDE: &str = "(outside repo)";

/// Where a hover popup is anchored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverAt {
    /// The editor cursor (Ctrl+K); the popup takes ↑/↓ for scrolling.
    Cursor,
    /// A screen cell (mouse).
    Screen(u16, u16),
}

#[derive(Debug, Clone)]
pub struct Hover {
    pub lines: Vec<(String, Option<String>)>,
    pub at: HoverAt,
    pub scroll: usize,
}

/// Several definition results to choose from.
#[derive(Debug, Clone)]
pub struct Picker {
    pub targets: Vec<Target>,
    pub selected: usize,
    pub rows_rect: Option<Rect>,
}

/// A definition target: absolute path, 0-based line and char column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub abs: PathBuf,
    pub line: usize,
    pub col: usize,
}

/// A position on the jump stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub path: String,
    pub line: usize,
    pub col: usize,
}

/// Normalize a definition response (Location, Location[], LocationLink[]).
pub fn parse_locations(v: &Value) -> Vec<(String, u32, u32)> {
    let one = |l: &Value| -> Option<(String, u32, u32)> {
        let uri = l["uri"].as_str().or_else(|| l["targetUri"].as_str())?;
        let r = if l["targetSelectionRange"].is_object() {
            &l["targetSelectionRange"]
        } else if l["range"].is_object() {
            &l["range"]
        } else {
            &l["targetRange"]
        };
        Some((
            uri.to_string(),
            r["start"]["line"].as_u64()? as u32,
            r["start"]["character"].as_u64()? as u32,
        ))
    };
    match v {
        Value::Array(a) => a.iter().filter_map(one).collect(),
        Value::Object(_) => one(v).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Plain text of a hover result (MarkupContent, MarkedString or an array).
pub fn hover_text(v: &Value) -> Option<String> {
    let c = &v["contents"];
    let one = |x: &Value| -> Option<String> {
        match x {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => {
                let val = o.get("value")?.as_str()?;
                match o.get("language").and_then(|l| l.as_str()) {
                    Some(lang) => Some(format!("```{lang}\n{val}\n```")),
                    None => Some(val.to_string()),
                }
            }
            _ => None,
        }
    };
    let s = match c {
        Value::Array(a) => a.iter().filter_map(one).collect::<Vec<_>>().join("\n\n"),
        other => one(other)?,
    };
    (!s.trim().is_empty()).then_some(s)
}

impl App {
    /// Absolute path of a repo-relative (or outside-repo) path.
    pub fn abs_path(&self, rel: &str) -> PathBuf {
        self.external
            .get(rel)
            .cloned()
            .unwrap_or_else(|| self.root.join(rel))
    }

    pub fn close_hover(&mut self) {
        if self.hover.is_some() {
            self.hover = None;
            self.needs_render = true;
        }
        self.hover_gen += 1;
    }

    /// Ask for hover at the cursor (Ctrl+K) or at the mouse position.
    pub fn request_hover(&mut self, mouse: bool) {
        let Some(path) = self.current_path() else {
            return;
        };
        let Some(&srv) = self.lsp.docs.get(&path) else {
            return;
        };
        self.lsp_sync();
        let uri = path_to_uri(&self.abs_path(&path));
        let pos = if mouse {
            let Some((x, y, _)) = self.mouse_pos else {
                return;
            };
            let Some((line, col)) = self.pos_at(x, y) else {
                return;
            };
            let b = &self.buffers[&path];
            let text = cursor::line_text(&b.rope, line);
            let enc = self.lsp.reg.servers[srv].enc;
            (line as u32, char_to_lsp_col(&text, col, enc))
        } else {
            let Some((l, c, _)) = self.cursor_lsp_pos(&path) else {
                return;
            };
            (l, c)
        };
        let s = &mut self.lsp.reg.servers[srv];
        if !s.initialized || s.caps["hoverProvider"].is_null() {
            return;
        }
        self.hover_gen += 1;
        self.hover_mouse = mouse;
        s.request(
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": {"line": pos.0, "character": pos.1}}),
            Pending::Hover(path, self.hover_gen),
        );
    }

    pub fn on_hover_response(&mut self, path: String, generation: u64, r: Value) {
        if generation != self.hover_gen || self.current_path().as_deref() != Some(&path) {
            return;
        }
        let mut md = String::new();
        if !self.hover_mouse
            && let Some(d) = self.diag_at_cursor()
        {
            let icon = match d.severity {
                1 => "✖ ",
                2 => "⚠ ",
                _ => "● ",
            };
            md.push_str(icon);
            md.push_str(&d.message);
            md.push_str("\n\n");
        }
        if let Some(t) = hover_text(&r) {
            md.push_str(&t);
        }
        if md.trim().is_empty() {
            return;
        }
        let at = if self.hover_mouse {
            match self.mouse_pos {
                Some((x, y, _)) => HoverAt::Screen(x, y),
                None => return,
            }
        } else {
            HoverAt::Cursor
        };
        self.lsp.diag_full = false;
        self.hover = Some(Hover {
            lines: markdown_lines(&md),
            at,
            scroll: 0,
        });
        self.needs_render = true;
    }

    /// ↑/↓ scroll a keyboard hover; Esc closes it.
    pub fn on_hover_key(&mut self, k: KeyEvent) -> bool {
        if self.picker.is_some() {
            return self.on_picker_key(k);
        }
        let Some(h) = self.hover.as_mut() else {
            return false;
        };
        match k.code {
            KeyCode::Esc => {
                self.close_hover();
                true
            }
            KeyCode::Up if h.at == HoverAt::Cursor => {
                h.scroll = h.scroll.saturating_sub(1);
                true
            }
            KeyCode::Down if h.at == HoverAt::Cursor => {
                h.scroll += 1;
                true
            }
            _ => false,
        }
    }

    pub fn scroll_hover(&mut self, up: bool) -> bool {
        let Some(h) = self.hover.as_mut() else {
            return false;
        };
        h.scroll = if up {
            h.scroll.saturating_sub(1)
        } else {
            h.scroll + 1
        };
        true
    }

    /// Mouse motion over the diff: hover after the mouse rests.
    /// The identifier under a screen cell, as (line, start, end) char
    /// columns, when Ctrl+click could jump to its definition there.
    pub fn link_at(&self, x: u16, y: u16) -> Option<(usize, usize, usize)> {
        let path = self.current_path()?;
        if !self.lsp.docs.contains_key(&path) {
            return None;
        }
        let g = self.geom?;
        if y < g.body_y || y >= g.body_y + g.body_h || x < g.code_x || x >= g.code_x + g.code_w {
            return None;
        }
        // Exactly this row (no snapping to a nearby line, unlike clicks).
        let line = self.row_new_line(self.scroll_y + (y - g.body_y) as usize)?;
        let b = self.buffers.get(&path)?;
        let text = cursor::line_text(&b.rope, line);
        let dcol = (x - g.code_x) as usize + self.scroll_x;
        let chars: Vec<char> = text.chars().collect();
        let col = cursor::display_to_char(&text, dcol, self.cfg.tab_width);
        // The cell must be on the character, not past the end of the line.
        if col >= chars.len() || cursor::char_to_display(&text, col + 1, self.cfg.tab_width) <= dcol
        {
            return None;
        }
        if !cursor::is_ident(chars[col]) {
            return None;
        }
        let mut a = col;
        while a > 0 && cursor::is_ident(chars[a - 1]) {
            a -= 1;
        }
        let mut e = col;
        while e < chars.len() && cursor::is_ident(chars[e]) {
            e += 1;
        }
        Some((line, a, e))
    }

    /// Mouse motion over the diff: hover after the mouse rests; with Ctrl
    /// held, underline the identifier under it like a link (as VS Code does
    /// for Ctrl+click go to definition).
    pub fn mouse_moved(&mut self, x: u16, y: u16, m: KeyModifiers) {
        let link = if m.contains(KeyModifiers::CONTROL) {
            self.link_at(x, y)
        } else {
            None
        };
        if link != self.link_hover {
            self.link_hover = link;
            self.needs_render = true;
        }
        if link.is_some() {
            // The link takes over from the hover popup.
            self.close_hover();
            self.mouse_pos = Some((x, y, Instant::now()));
            return;
        }
        if let Some((px, py, _)) = self.mouse_pos
            && (px, py) == (x, y)
        {
            return;
        }
        if matches!(self.hover.as_ref().map(|h| h.at), Some(HoverAt::Screen(..))) {
            self.close_hover();
        }
        self.mouse_pos = Some((x, y, Instant::now()));
        if self.pos_at(x, y).is_none() || self.current_path().is_none() {
            return;
        }
        self.hover_gen += 1;
        self.schedule(Timer::MouseHover(self.hover_gen), DIAG_HOVER_DELAY);
        self.schedule(Timer::Hover(self.hover_gen), HOVER_DELAY);
    }

    pub fn on_timer_hover(&mut self, t: Timer) {
        match t {
            Timer::MouseHover(g) if g == self.hover_gen => {
                // A diagnostic under the mouse shows after 400 ms.
                let Some((x, y, _)) = self.mouse_pos else {
                    return;
                };
                let Some(path) = self.current_path() else {
                    return;
                };
                let Some((line, col)) = self.pos_at(x, y) else {
                    return;
                };
                let Some(b) = self.buffers.get(&path) else {
                    return;
                };
                let text = cursor::line_text(&b.rope, line);
                let d = self.diags_for(&path).iter().find(|d| {
                    d.sl as usize <= line
                        && line <= d.el as usize
                        && col
                            >= if d.sl as usize == line {
                                lsp_col_to_char(&text, d.sc, d.enc)
                            } else {
                                0
                            }
                        && col
                            <= if d.el as usize == line {
                                lsp_col_to_char(&text, d.ec, d.enc)
                            } else {
                                usize::MAX
                            }
                });
                if let Some(d) = d {
                    self.hover = Some(Hover {
                        lines: markdown_lines(&d.message),
                        at: HoverAt::Screen(x, y),
                        scroll: 0,
                    });
                }
            }
            // LSP hover after 500 ms (a diagnostic shown at 400 ms stays
            // until the response replaces it).
            Timer::Hover(g) if g == self.hover_gen => self.request_hover(true),
            _ => {}
        }
    }

    pub fn render_hover(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(h) = self.hover.clone() else { return };
        let (ax, ay) = match h.at {
            HoverAt::Cursor => match self.cursor_screen() {
                Some(p) => p,
                None => return,
            },
            HoverAt::Screen(x, y) => (x, y),
        };
        let t = self.theme.clone();
        let mut lines: Vec<(String, Option<String>)> = Vec::new();
        for (l, code) in &h.lines {
            if code.is_some() {
                lines.push((l.clone(), code.clone()));
            } else {
                for w in crate::ui::popup::wrap(l, (HOVER_W - 4) as usize) {
                    lines.push((w, None));
                }
            }
        }
        let body = (HOVER_H - 2) as usize;
        let max_scroll = lines.len().saturating_sub(body);
        let scroll = h.scroll.min(max_scroll);
        if let Some(hm) = self.hover.as_mut() {
            hm.scroll = scroll;
        }
        let shown: Vec<_> = lines.into_iter().skip(scroll).take(body).collect();
        let w = (shown.iter().map(|l| l.0.width()).max().unwrap_or(0) as u16 + 4)
            .clamp(10, HOVER_W)
            .min(area.width);
        let hh = shown.len() as u16 + 2;
        // Above the line, or below it if there's no room.
        let y = if ay >= hh { ay - hh } else { ay + 1 };
        let x = ax.min(area.width.saturating_sub(w));
        let inner = crate::ui::popup::frame(buf, Rect::new(x, y, w, hh), &t);
        self.draw_md_lines(buf, inner, &shown);
    }

    // ------------------------------------------------------------------
    // Go to definition
    // ------------------------------------------------------------------

    /// F12 / Ctrl+O in edit mode.
    pub fn on_edit_key_nav(&mut self, k: KeyEvent) -> bool {
        match k.code {
            KeyCode::F(12) => {
                self.goto_definition();
                true
            }
            KeyCode::Char('o') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                self.jump_back();
                true
            }
            _ => false,
        }
    }

    pub fn goto_definition(&mut self) {
        let Some(path) = self.current_path() else {
            return;
        };
        let Some(&srv) = self.lsp.docs.get(&path) else {
            self.show_toast("no language server for this file");
            return;
        };
        self.lsp_sync();
        let uri = path_to_uri(&self.abs_path(&path));
        let Some((line, col, _)) = self.cursor_lsp_pos(&path) else {
            return;
        };
        let s = &mut self.lsp.reg.servers[srv];
        if !s.initialized {
            return;
        }
        self.def_gen += 1;
        s.request(
            "textDocument/definition",
            json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": col}}),
            Pending::Definition(path, self.def_gen),
        );
    }

    pub fn on_definition_response(&mut self, path: String, generation: u64, r: Value) {
        if generation != self.def_gen {
            return;
        }
        let enc = self
            .lsp
            .docs
            .get(&path)
            .map(|&i| self.lsp.reg.servers[i].enc)
            .unwrap_or_default();
        let targets: Vec<Target> = parse_locations(&r)
            .into_iter()
            .filter_map(|(uri, line, ch)| {
                let abs = uri_to_path(&uri)?;
                // convert the column against the target's text
                let text = std::fs::read_to_string(&abs).unwrap_or_default();
                let lt = text.split('\n').nth(line as usize).unwrap_or("");
                Some(Target {
                    abs,
                    line: line as usize,
                    col: lsp_col_to_char(lt.trim_end_matches('\r'), ch, enc),
                })
            })
            .collect();
        match targets.len() {
            0 => self.show_toast("no definition found"),
            1 => self.jump_to(&targets[0], true),
            _ => {
                self.picker = Some(Picker {
                    targets,
                    selected: 0,
                    rows_rect: None,
                })
            }
        }
        self.needs_render = true;
    }

    /// Repo-relative key for an absolute path; files outside the repo get an
    /// entry under the `(outside repo)` folder (read-only).
    fn key_for(&mut self, abs: &Path) -> String {
        let abs_c = std::fs::canonicalize(abs).unwrap_or_else(|_| abs.to_path_buf());
        if let Ok(rel) = abs_c.strip_prefix(&self.root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
        if let Some((k, _)) = self.external.iter().find(|(_, p)| **p == abs_c) {
            return k.clone();
        }
        let name = abs_c
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let mut key = format!("{OUTSIDE}/{name}");
        let mut n = 2;
        while self.external.contains_key(&key) {
            key = format!("{OUTSIDE}/{n}-{name}");
            n += 1;
        }
        self.external.insert(key.clone(), abs_c);
        self.readonly_paths
            .insert(key.clone(), "outside the repo — read-only".into());
        key
    }

    /// Open `path` at (line, col): select and reveal it in the tree (even if
    /// the filter hides it), place the line a third of the way down, and
    /// enter edit mode.
    pub fn open_at(&mut self, path: &str, line: usize, col: usize) {
        if !self.files.contains_key(path) {
            let info = crate::git::status::FileInfo::clean();
            self.files.insert(path.to_string(), info);
            self.rebuild_tree();
        }
        let Some(id) = self.tree.get(path) else {
            return;
        };
        self.pinned = Some(path.to_string());
        self.leave_edit_mode();
        self.reveal(id);
        self.ensure_view();
        let h = self.diff_rows_height();
        if let Some(&row) = self.view.new_rows.get(line)
            && row != usize::MAX
        {
            self.scroll_y = row.saturating_sub(h / 3);
        }
        if self.edit_block_reason().is_none() {
            self.enter_edit(Some((line, col)));
            self.reveal_cursor = false;
        } else {
            self.focus = crate::app::Focus::Diff;
        }
        self.needs_render = true;
    }

    pub fn jump_to(&mut self, t: &Target, push: bool) {
        if push
            && let Some(p) = self.current_path()
            && let Some(b) = self.buffers.get(&p)
        {
            let (line, col) = b.cursor_line_col();
            self.jumps.push(Jump { path: p, line, col });
        }
        let key = self.key_for(&t.abs);
        self.open_at(&key, t.line, t.col);
    }

    /// Ctrl+O: back to where the last jump started.
    pub fn jump_back(&mut self) {
        let Some(j) = self.jumps.pop() else {
            self.show_toast("jump stack is empty");
            return;
        };
        self.open_at(&j.path, j.line, j.col);
    }

    fn on_picker_key(&mut self, k: KeyEvent) -> bool {
        let Some(p) = self.picker.as_mut() else {
            return false;
        };
        let n = p.targets.len();
        match k.code {
            KeyCode::Up => p.selected = (p.selected + n - 1) % n,
            KeyCode::Down => p.selected = (p.selected + 1) % n,
            KeyCode::Enter | KeyCode::Tab => {
                let t = p.targets[p.selected].clone();
                self.picker = None;
                self.jump_to(&t, true);
            }
            KeyCode::Esc => self.picker = None,
            _ => return true,
        }
        self.needs_render = true;
        true
    }

    fn picker_label(&self, t: &Target) -> String {
        let shown = t
            .abs
            .strip_prefix(&self.root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| t.abs.to_string_lossy().into_owned());
        format!("{shown}:{}", t.line + 1)
    }

    pub fn render_picker(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(p) = self.picker.clone() else { return };
        let t = self.theme.clone();
        let labels: Vec<String> = p.targets.iter().map(|x| self.picker_label(x)).collect();
        let n = labels.len().min(crate::completion::MAX_ROWS);
        let w = (labels.iter().map(|l| l.width()).max().unwrap_or(0) as u16 + 4)
            .clamp(crate::completion::MIN_W, crate::completion::MAX_W)
            .min(area.width);
        let h = n as u16 + 2;
        let (cx, cy) = self
            .cursor_screen()
            .unwrap_or((area.width / 3, area.height / 3));
        let bottom = area.height.saturating_sub(2);
        let y = if cy + 1 + h <= bottom {
            cy + 1
        } else {
            cy.saturating_sub(h)
        };
        let x = cx.min(area.width.saturating_sub(w));
        let rect = Rect::new(x, y, w, h);
        let inner = crate::ui::popup::frame(buf, rect, &t);
        let first = p.selected.saturating_sub(n.saturating_sub(1));
        for (row, (i, l)) in labels.iter().enumerate().skip(first).take(n).enumerate() {
            let ry = inner.y + row as u16;
            let bg = if i == p.selected {
                t.accent_900
            } else {
                t.surface
            };
            crate::ui::set_bg(
                buf,
                Rect::new(rect.x + 1, ry, rect.width.saturating_sub(2), 1),
                bg,
            );
            crate::ui::put_trunc(
                buf,
                inner.x,
                ry,
                l,
                Style::default().fg(t.text).bg(bg),
                inner.width,
            );
        }
        if let Some(pm) = self.picker.as_mut() {
            pm.rows_rect = Some(Rect::new(rect.x, inner.y, rect.width, n as u16));
        }
    }

    /// Clicks in the picker choose a target.
    pub fn mouse_down_picker(&mut self, x: u16, y: u16) -> bool {
        let Some(p) = &self.picker else { return false };
        let Some(r) = p.rows_rect else { return false };
        if x >= r.x && x < r.right() && y >= r.y && y < r.bottom() {
            let n = r.height as usize;
            let first = p.selected.saturating_sub(n.saturating_sub(1));
            let i = first + (y - r.y) as usize;
            if let Some(t) = p.targets.get(i).cloned() {
                self.picker = None;
                self.jump_to(&t, true);
            }
            return true;
        }
        self.picker = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations() {
        let one = json!({"uri": "file:///a.go", "range": {"start": {"line": 3, "character": 5}, "end": {"line": 3, "character": 9}}});
        assert_eq!(parse_locations(&one), vec![("file:///a.go".into(), 3, 5)]);
        let links = json!([{"targetUri": "file:///b.go", "targetRange": {"start": {"line": 1, "character": 0}, "end": {"line": 9, "character": 0}},
            "targetSelectionRange": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 8}}}]);
        assert_eq!(parse_locations(&links), vec![("file:///b.go".into(), 2, 4)]);
        assert!(parse_locations(&Value::Null).is_empty());
    }

    #[test]
    fn hover_contents() {
        assert_eq!(
            hover_text(&json!({"contents": {"kind": "markdown", "value": "x"}})).as_deref(),
            Some("x")
        );
        assert_eq!(
            hover_text(&json!({"contents": [{"language": "go", "value": "func f()"}, "doc"]}))
                .as_deref(),
            Some("```go\nfunc f()\n```\n\ndoc")
        );
        assert_eq!(hover_text(&json!({"contents": ""})), None);
    }
}
