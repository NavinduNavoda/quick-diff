//! LSP integration (milestone 5): starting servers, document sync,
//! diagnostics. Completion, hover and definition build on this.

use std::collections::HashMap;
use std::time::Instant;

use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::backend::{UNDERCURL, underline_color_supported};
use crate::editor::cursor;
use crate::lsp::client::{Event, LspEvent};
use crate::lsp::convert::{Encoding, char_to_lsp_col, lsp_col_to_char, path_to_uri, uri_to_path};
use crate::lsp::registry::{Pending, Registry, Server, language_id, workspace_root};

/// A diagnostic, kept in the server's position encoding and converted to
/// char columns against the current text when drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub sl: u32,
    pub sc: u32,
    pub el: u32,
    pub ec: u32,
    /// 1 error, 2 warning, 3 info, 4 hint.
    pub severity: u8,
    pub message: String,
    pub enc: Encoding,
}

/// LSP state owned by the app.
#[derive(Default)]
pub struct LspState {
    pub reg: Registry,
    /// Repo path → server index, for buffers that have a server.
    pub docs: HashMap<String, usize>,
    /// Paths known to have no server.
    pub none: std::collections::HashSet<String>,
    pub diags: HashMap<String, Vec<Diag>>,
    /// Ctrl+K: show the diagnostic under the cursor in full.
    pub diag_full: bool,
    pub quitting: bool,
}

impl App {
    pub fn init_lsp(&mut self) {
        let configs = if self.opts.no_lsp {
            Vec::new()
        } else {
            self.cfg.servers()
        };
        self.lsp.reg = Registry::new(configs);
    }

    /// The server for a path, starting it the first time it's needed.
    pub fn server_for(&mut self, path: &str) -> Option<usize> {
        if let Some(&i) = self.lsp.docs.get(path) {
            return (!self.lsp.reg.servers[i].dead).then_some(i);
        }
        if self.lsp.none.contains(path) {
            return None;
        }
        let Some(cfg) = self.lsp.reg.config_for(path).cloned() else {
            self.lsp.none.insert(path.to_string());
            return None;
        };
        if self.lsp.reg.off.contains(&cfg.language) {
            return None;
        }
        let root = workspace_root(&self.root, path, &cfg.root_markers);
        let key = (cfg.language.clone(), root.clone());
        let i = match self.lsp.reg.by_key.get(&key) {
            Some(&i) => i,
            None => {
                let i = self.lsp.reg.servers.len();
                self.lsp.reg.servers.push(Server {
                    cfg,
                    root,
                    tx: None,
                    generation: 0,
                    initialized: false,
                    caps: Value::Null,
                    enc: Encoding::Utf16,
                    sync: 2,
                    next_id: 0,
                    pending: HashMap::new(),
                    policy: Default::default(),
                    dead: false,
                });
                self.lsp.reg.by_key.insert(key, i);
                if !self.start_server(i) {
                    return None;
                }
                i
            }
        };
        if self.lsp.reg.servers[i].dead {
            return None;
        }
        self.lsp.docs.insert(path.to_string(), i);
        Some(i)
    }

    fn start_server(&mut self, i: usize) -> bool {
        if tokio::runtime::Handle::try_current().is_err() {
            return false;
        }
        let s = &mut self.lsp.reg.servers[i];
        s.generation += 1;
        s.initialized = false;
        s.pending.clear();
        let cmd = s.cfg.command.clone();
        let lang = s.cfg.language.clone();
        match crate::lsp::client::spawn(
            &cmd,
            &s.cfg.args,
            &s.root,
            i,
            s.generation,
            self.tx.clone(),
        ) {
            Ok(tx) => {
                s.tx = Some(tx);
                let root_uri = path_to_uri(&s.root);
                let name = s
                    .root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let params = json!({
                    "processId": std::process::id(),
                    "rootUri": root_uri,
                    "rootPath": s.root.to_string_lossy(),
                    "workspaceFolders": [{"uri": root_uri, "name": name}],
                    "clientInfo": {"name": "quickdiff", "version": env!("CARGO_PKG_VERSION")},
                    "capabilities": {
                        "general": {"positionEncodings": ["utf-8", "utf-16"]},
                        "workspace": {"workspaceFolders": true, "configuration": true},
                        "textDocument": {
                            "synchronization": {"didSave": true, "dynamicRegistration": false},
                            "completion": {
                                "completionItem": {
                                    "snippetSupport": true,
                                    "resolveSupport": {"properties": ["documentation", "detail", "additionalTextEdits"]},
                                    "documentationFormat": ["markdown", "plaintext"],
                                    "insertReplaceSupport": false,
                                },
                                "contextSupport": true,
                            },
                            "hover": {"contentFormat": ["markdown", "plaintext"]},
                            "definition": {"linkSupport": true},
                            "publishDiagnostics": {"relatedInformation": false, "versionSupport": true},
                        },
                        "window": {"workDoneProgress": false},
                    },
                });
                s.request("initialize", params, Pending::Initialize);
                true
            }
            Err(e) => {
                s.dead = true;
                self.lsp.reg.off.insert(lang.clone());
                let msg = if e.kind() == std::io::ErrorKind::NotFound {
                    format!("{cmd} not found — LSP off for {lang}")
                } else {
                    format!("{cmd} failed to start — LSP off for {lang}")
                };
                tracing::warn!("{msg}: {e}");
                self.show_toast(&msg);
                false
            }
        }
    }

    /// Open documents and send pending changes (after each batch).
    pub fn lsp_sync(&mut self) {
        if self.opts.no_lsp {
            return;
        }
        let paths: Vec<String> = self.buffers.keys().cloned().collect();
        for p in paths {
            let Some(i) = self.server_for(&p) else {
                continue;
            };
            let s = &self.lsp.reg.servers[i];
            if !s.initialized {
                continue;
            }
            let uri = path_to_uri(&self.root.join(&p));
            let b = self.buffers.get_mut(&p).expect("buffer");
            if !b.lsp_open {
                s.notify(
                    "textDocument/didOpen",
                    json!({"textDocument": {
                        "uri": uri,
                        "languageId": language_id(&p, &b.lang),
                        "version": b.version,
                        "text": b.rope.to_string(),
                    }}),
                );
                b.lsp_open = true;
                b.lsp_changes.clear();
                b.lsp_full_resync = false;
                continue;
            }
            if s.sync == 0 || (b.lsp_changes.is_empty() && !b.lsp_full_resync) {
                b.lsp_changes.clear();
                continue;
            }
            let changes: Vec<Value> = if s.sync == 1 || b.lsp_full_resync {
                vec![json!({"text": b.rope.to_string()})]
            } else {
                let col = |p: &crate::editor::ops::LspPos| match s.enc {
                    Encoding::Utf8 => p.utf8,
                    Encoding::Utf16 => p.utf16,
                };
                b.lsp_changes
                    .iter()
                    .map(|c| {
                        json!({
                            "range": {
                                "start": {"line": c.start.line, "character": col(&c.start)},
                                "end": {"line": c.end.line, "character": col(&c.end)},
                            },
                            "text": c.text,
                        })
                    })
                    .collect()
            };
            b.lsp_changes.clear();
            b.lsp_full_resync = false;
            s.notify(
                "textDocument/didChange",
                json!({"textDocument": {"uri": uri, "version": b.version}, "contentChanges": changes}),
            );
        }
    }

    pub fn after_save(&mut self, path: &str) {
        self.lsp_sync();
        if let Some(&i) = self.lsp.docs.get(path) {
            let s = &self.lsp.reg.servers[i];
            if s.initialized {
                let uri = path_to_uri(&self.root.join(path));
                s.notify(
                    "textDocument/didSave",
                    json!({"textDocument": {"uri": uri}}),
                );
            }
        }
    }

    /// Close documents and shut servers down (on quit).
    pub fn lsp_shutdown(&mut self) -> bool {
        self.lsp.quitting = true;
        let mut any = false;
        let docs: Vec<(String, usize)> =
            self.lsp.docs.iter().map(|(p, i)| (p.clone(), *i)).collect();
        for (p, i) in docs {
            let s = &self.lsp.reg.servers[i];
            if s.initialized && self.buffers.get(&p).is_some_and(|b| b.lsp_open) {
                let uri = path_to_uri(&self.root.join(&p));
                s.notify(
                    "textDocument/didClose",
                    json!({"textDocument": {"uri": uri}}),
                );
            }
        }
        for s in &mut self.lsp.reg.servers {
            if s.initialized {
                s.request("shutdown", Value::Null, Pending::Shutdown);
                s.notify("exit", Value::Null);
                any = true;
            }
        }
        any
    }

    pub fn on_lsp(&mut self, ev: Event) {
        let i = ev.server;
        let Some(s) = self.lsp.reg.servers.get(i) else {
            return;
        };
        if s.generation != ev.generation {
            return;
        }
        match ev.event {
            LspEvent::Exited => self.on_server_exit(i),
            LspEvent::Message(v) => {
                let method = v.get("method").and_then(|m| m.as_str()).map(String::from);
                match (method, v.get("id").cloned()) {
                    (Some(m), Some(id)) => self.on_server_request(i, &m, id, &v),
                    (Some(m), None) => self.on_server_notification(&m, &v),
                    (None, Some(id)) => {
                        let Some(id) = id.as_i64() else { return };
                        let Some(p) = self.lsp.reg.servers[i].pending.remove(&id) else {
                            return;
                        };
                        if let Some(err) = v.get("error") {
                            tracing::debug!("lsp error for {p:?}: {err}");
                        }
                        let result = v.get("result").cloned().unwrap_or(Value::Null);
                        match p {
                            Pending::Initialize => self.on_initialized(i, result),
                            Pending::Shutdown => {}
                            other => self.on_lsp_response(i, other, result),
                        }
                    }
                    (None, None) => {}
                }
            }
        }
        self.needs_render = true;
    }

    fn on_initialized(&mut self, i: usize, result: Value) {
        let s = &mut self.lsp.reg.servers[i];
        let caps = result.get("capabilities").cloned().unwrap_or(Value::Null);
        s.enc = Encoding::from_server(caps["positionEncoding"].as_str());
        s.sync = match &caps["textDocumentSync"] {
            Value::Number(n) => n.as_u64().unwrap_or(1) as u8,
            Value::Object(o) => o.get("change").and_then(|c| c.as_u64()).unwrap_or(0) as u8,
            _ => 1,
        };
        s.caps = caps;
        s.initialized = true;
        s.notify("initialized", json!({}));
        self.lsp_sync();
    }

    fn on_server_request(&mut self, i: usize, method: &str, id: Value, v: &Value) {
        let s = &self.lsp.reg.servers[i];
        let result = match method {
            "workspace/configuration" => {
                let n = v["params"]["items"]
                    .as_array()
                    .map(|a| a.len())
                    .unwrap_or(0);
                Value::Array(vec![Value::Null; n])
            }
            "workspace/workspaceFolders" => {
                let uri = path_to_uri(&s.root);
                json!([{"uri": uri, "name": "root"}])
            }
            _ => Value::Null,
        };
        s.send(crate::lsp::transport::response(id, result));
    }

    fn on_server_notification(&mut self, method: &str, v: &Value) {
        if method != "textDocument/publishDiagnostics" {
            return;
        }
        let Ok(p) =
            serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(v["params"].clone())
        else {
            return;
        };
        let Some(abs) = uri_to_path(p.uri.as_str()) else {
            return;
        };
        let Ok(rel) = abs.strip_prefix(&self.root) else {
            return;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let enc = self
            .lsp
            .docs
            .get(&rel)
            .map(|&i| self.lsp.reg.servers[i].enc)
            .unwrap_or_default();
        let diags: Vec<Diag> = p
            .diagnostics
            .iter()
            .map(|d| Diag {
                sl: d.range.start.line,
                sc: d.range.start.character,
                el: d.range.end.line,
                ec: d.range.end.character,
                severity: match d.severity {
                    Some(s) if s == lsp_types::DiagnosticSeverity::WARNING => 2,
                    Some(s) if s == lsp_types::DiagnosticSeverity::INFORMATION => 3,
                    Some(s) if s == lsp_types::DiagnosticSeverity::HINT => 4,
                    _ => 1,
                },
                message: d.message.clone(),
                enc,
            })
            .collect();
        if diags.is_empty() {
            self.lsp.diags.remove(&rel);
        } else {
            self.lsp.diags.insert(rel, diags);
        }
    }

    fn on_server_exit(&mut self, i: usize) {
        if self.lsp.quitting {
            return;
        }
        let docs: Vec<String> = self
            .lsp
            .docs
            .iter()
            .filter(|(_, s)| **s == i)
            .map(|(p, _)| p.clone())
            .collect();
        for p in &docs {
            if let Some(b) = self.buffers.get_mut(p) {
                b.lsp_open = false;
            }
        }
        let s = &mut self.lsp.reg.servers[i];
        s.tx = None;
        s.initialized = false;
        if s.policy.allow(Instant::now()) {
            tracing::warn!("{} exited; restarting", s.cfg.command);
            self.start_server(i);
        } else {
            s.dead = true;
            let msg = format!("{} stopped — LSP off for {}", s.cfg.command, s.cfg.language);
            self.lsp.reg.off.insert(s.cfg.language.clone());
            for p in &docs {
                self.lsp.diags.remove(p);
            }
            self.show_toast(&msg);
        }
    }

    /// LSP position (line, character) of the cursor in the current buffer.
    pub fn cursor_lsp_pos(&self, path: &str) -> Option<(u32, u32, Encoding)> {
        let i = *self.lsp.docs.get(path)?;
        let enc = self.lsp.reg.servers[i].enc;
        let b = self.buffers.get(path)?;
        let (line, col) = b.cursor_line_col();
        let text = cursor::line_text(&b.rope, line);
        Some((line as u32, char_to_lsp_col(&text, col, enc), enc))
    }

    // ------------------------------------------------------------------
    // Diagnostics
    // ------------------------------------------------------------------

    pub fn diags_for(&self, path: &str) -> &[Diag] {
        self.lsp
            .diags
            .get(path)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn diag_counts(&self) -> (usize, usize) {
        let Some(p) = self.current_path() else {
            return (0, 0);
        };
        let d = self.diags_for(&p);
        (
            d.iter().filter(|d| d.severity == 1).count(),
            d.iter().filter(|d| d.severity == 2).count(),
        )
    }

    pub fn has_errors(&self, path: &str) -> bool {
        self.diags_for(path).iter().any(|d| d.severity == 1)
    }

    pub fn severity_color(&self, s: u8) -> Color {
        match s {
            1 => self.theme.del,
            2 => self.theme.modc,
            _ => self.theme.accent_300,
        }
    }

    /// Char-column range of a diagnostic on a line (at least one char).
    fn diag_cols(d: &Diag, line: u32, text: &str) -> (usize, usize) {
        let len = text.chars().count();
        let cs = if d.sl == line {
            lsp_col_to_char(text, d.sc, d.enc)
        } else {
            0
        };
        let ce = if d.el == line {
            lsp_col_to_char(text, d.ec, d.enc)
        } else {
            len
        };
        if ce > cs {
            (cs, ce)
        } else if cs >= len && len > 0 {
            (len - 1, len)
        } else {
            (cs, cs + 1)
        }
    }

    /// Diagnostics touching 0-based `line`, most severe first.
    fn diags_on(&self, path: &str, line: u32) -> Vec<&Diag> {
        let mut v: Vec<&Diag> = self
            .diags_for(path)
            .iter()
            .filter(|d| d.sl <= line && line <= d.el)
            .collect();
        v.sort_by_key(|d| d.severity);
        v
    }

    pub fn draw_diag_marker(&self, buf: &mut TBuf, x: u16, y: u16, line: u32, bg: Color) {
        let Some(p) = self.current_path() else { return };
        if let Some(d) = self.diags_on(&p, line - 1).first() {
            let st = Style::default().fg(self.severity_color(d.severity)).bg(bg);
            crate::ui::put(buf, x, y, "●", st, x + 1);
        }
    }

    pub fn draw_diagnostics(&self, buf: &mut TBuf, x: u16, y: u16, w: u16, line: u32, text: &str) {
        let Some(p) = self.current_path() else { return };
        let tab = self.cfg.tab_width;
        for d in self.diags_on(&p, line - 1).into_iter().rev() {
            let (cs, ce) = Self::diag_cols(d, line - 1, text);
            let d0 = cursor::char_to_display(text, cs, tab);
            let d1 = cursor::char_to_display(text, ce, tab).max(d0 + 1);
            let color = self.severity_color(d.severity);
            for dc in d0..d1 {
                if dc < self.scroll_x || dc - self.scroll_x >= w as usize {
                    continue;
                }
                if let Some(c) = buf.cell_mut((x + (dc - self.scroll_x) as u16, y)) {
                    c.modifier.insert(UNDERCURL);
                    if underline_color_supported() {
                        c.underline_color = color;
                    } else {
                        c.fg = color;
                    }
                }
            }
        }
    }

    /// The diagnostic under the editor cursor.
    pub fn diag_at_cursor(&self) -> Option<Diag> {
        if !self.editing {
            return None;
        }
        let p = self.current_path()?;
        let b = self.buffers.get(&p)?;
        let (line, col) = b.cursor_line_col();
        let text = cursor::line_text(&b.rope, line);
        self.diags_on(&p, line as u32)
            .into_iter()
            .find(|d| {
                let (cs, ce) = Self::diag_cols(d, line as u32, &text);
                col >= cs && col <= ce
            })
            .cloned()
    }

    /// The diagnostic message popup under the cursor line (1 line, or the
    /// full message after Ctrl+K).
    pub fn render_diag_popup(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(d) = self.diag_at_cursor() else {
            return;
        };
        let Some((cx, cy)) = self.cursor_screen() else {
            return;
        };
        let t = self.theme.clone();
        let icon = match d.severity {
            1 => "✖ ",
            2 => "⚠ ",
            _ => "● ",
        };
        let lines: Vec<String> = if self.lsp.diag_full {
            crate::ui::popup::wrap(&format!("{icon}{}", d.message), 56)
                .into_iter()
                .take(13)
                .collect()
        } else {
            vec![format!("{icon}{}", d.message.lines().next().unwrap_or(""))]
        };
        let max_w = area
            .width
            .saturating_sub(2)
            .min(if self.lsp.diag_full { 60 } else { 80 });
        let w = (lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16 + 4).min(max_w);
        let h = lines.len() as u16 + 2;
        let below = cy + 1 + h <= area.height.saturating_sub(2);
        let y = if below { cy + 1 } else { cy.saturating_sub(h) };
        let x = cx.min(area.width.saturating_sub(w));
        let inner = crate::ui::popup::frame(buf, Rect::new(x, y, w, h), &t);
        for (k, l) in lines.iter().enumerate() {
            let iy = inner.y + k as u16;
            let mut lx = inner.x;
            if k == 0 {
                lx = crate::ui::put(
                    buf,
                    lx,
                    iy,
                    icon,
                    Style::default()
                        .fg(self.severity_color(d.severity))
                        .bg(t.surface),
                    inner.right(),
                );
                let rest = l.strip_prefix(icon).unwrap_or(l);
                crate::ui::put_trunc(
                    buf,
                    lx,
                    iy,
                    rest,
                    Style::default().fg(t.text).bg(t.surface),
                    inner.right().saturating_sub(lx),
                );
            } else {
                crate::ui::put_trunc(
                    buf,
                    lx,
                    iy,
                    l,
                    Style::default().fg(t.text).bg(t.surface),
                    inner.width,
                );
            }
        }
    }
}
