//! Completion (milestone 6): triggering, client-side filtering and ranking,
//! the popup with its docs panel, and accepting items (text edits,
//! additional edits, snippets).

use std::time::Duration;

use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Msg};
use crate::editor::cursor::{self, is_ident};
use crate::lsp::convert::{Encoding, lsp_col_to_char, path_to_uri};
use crate::lsp::registry::Pending;
use crate::theme::Theme;

pub const TRIGGER_DELAY: Duration = Duration::from_millis(50);
pub const RESOLVE_DELAY: Duration = Duration::from_millis(100);
pub const MAX_ROWS: usize = 8;
pub const MIN_W: u16 = 34;
pub const MAX_W: u16 = 64;

/// Timers (sent back as `Msg::Timer` after a delay).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timer {
    Completion(u64),
    Resolve(u64),
    Hover(u64),
    MouseHover(u64),
}

/// An LSP text edit: (start line, char), (end line, char) in server units, new text.
pub type TextEdit = ((u32, u32), (u32, u32), String);

/// A completion item, normalized from the server's.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub label: String,
    pub kind: u32,
    pub detail: Option<String>,
    pub filter_text: Option<String>,
    pub sort_text: Option<String>,
    pub insert_text: Option<String>,
    pub snippet: bool,
    /// textEdit: ((start line, char), (end line, char)) in server units, new text.
    pub text_edit: Option<TextEdit>,
    pub additional: Vec<TextEdit>,
    pub documentation: Option<String>,
    pub raw: Value,
}

fn range_of(v: &Value) -> Option<((u32, u32), (u32, u32))> {
    let p = |x: &Value| Some((x["line"].as_u64()? as u32, x["character"].as_u64()? as u32));
    Some((p(&v["start"])?, p(&v["end"])?))
}

fn doc_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("value").and_then(|x| x.as_str()).map(String::from),
        _ => None,
    }
}

impl Item {
    pub fn from_json(v: &Value) -> Option<Item> {
        let label = v["label"].as_str()?.to_string();
        let te = &v["textEdit"];
        let text_edit = if te.is_object() {
            let r = if te["range"].is_object() {
                range_of(&te["range"])
            } else {
                range_of(&te["insert"])
            };
            r.map(|(a, b)| (a, b, te["newText"].as_str().unwrap_or("").to_string()))
        } else {
            None
        };
        let additional = v["additionalTextEdits"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        let (s, t) = range_of(&e["range"])?;
                        Some((s, t, e["newText"].as_str()?.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Item {
            label,
            kind: v["kind"].as_u64().unwrap_or(0) as u32,
            detail: v["detail"].as_str().map(String::from),
            filter_text: v["filterText"].as_str().map(String::from),
            sort_text: v["sortText"].as_str().map(String::from),
            insert_text: v["insertText"].as_str().map(String::from),
            snippet: v["insertTextFormat"].as_u64() == Some(2),
            text_edit,
            additional,
            documentation: doc_text(&v["documentation"]),
            raw: v.clone(),
        })
    }
}

/// Icon and color for a `CompletionItemKind`.
pub fn kind_icon(kind: u32, t: &Theme) -> (&'static str, Color) {
    match kind {
        2..=4 => ("ƒ", t.accent_400),          // Method, Function, Constructor
        5 | 10 => ("◇", t.accent_300),         // Field, Property
        6 => ("x", t.accent_300),              // Variable
        7 | 8 | 13 | 22 | 25 => ("◈", t.modc), // Class, Interface, Enum, Struct, TypeParameter
        21 | 20 => ("π", t.accent_300),        // Constant, EnumMember
        14 => ("≡", t.dim),                    // Keyword
        9 => ("{}", t.str_),                   // Module
        1 => ("ab", t.dim),                    // Text
        15 => ("▭", t.text),                   // Snippet
        _ => ("•", t.dim),
    }
}

/// Case-insensitive subsequence match; returns matched char positions.
pub fn subsequence(word: &str, cand: &str) -> Option<Vec<usize>> {
    let w: Vec<char> = word.to_lowercase().chars().collect();
    let mut out = Vec::with_capacity(w.len());
    let mut wi = 0;
    for (i, c) in cand.chars().enumerate() {
        if wi < w.len() && c.to_lowercase().eq(std::iter::once(w[wi])) {
            out.push(i);
            wi += 1;
        }
    }
    (wi == w.len()).then_some(out)
}

/// Filter and rank: prefix matches first, then sortText, then label length.
pub fn filter(items: &[Item], word: &str) -> Vec<(usize, Vec<usize>)> {
    let lw = word.to_lowercase();
    let mut v: Vec<(usize, Vec<usize>, bool)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| {
            let key = it.filter_text.as_deref().unwrap_or(&it.label);
            subsequence(word, key)?;
            let prefix = key.to_lowercase().starts_with(&lw);
            let hl = subsequence(word, &it.label).unwrap_or_default();
            Some((i, hl, prefix))
        })
        .collect();
    v.sort_by(|a, b| {
        let (ia, ib) = (&items[a.0], &items[b.0]);
        b.2.cmp(&a.2)
            .then_with(|| {
                ia.sort_text
                    .as_deref()
                    .unwrap_or(&ia.label)
                    .cmp(ib.sort_text.as_deref().unwrap_or(&ib.label))
            })
            .then_with(|| ia.label.chars().count().cmp(&ib.label.chars().count()))
    });
    v.into_iter().map(|(i, hl, _)| (i, hl)).collect()
}

/// A parsed snippet: plain text plus tab stops (index, char offset, length).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    pub stops: Vec<(u32, usize, usize)>,
}

/// Expand `$1`, `${1}`, `${1:placeholder}`, `${1|a,b|}`, `$0`, `\$`.
pub fn parse_snippet(s: &str) -> Snippet {
    let chars: Vec<char> = s.chars().collect();
    let mut text = String::new();
    let mut len = 0usize;
    let mut stops: Vec<(u32, usize, usize)> = Vec::new();
    let mut i = 0;
    let push = |text: &mut String, len: &mut usize, c: char| {
        text.push(c);
        *len += 1;
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && "$}\\".contains(chars[i + 1]) {
            push(&mut text, &mut len, chars[i + 1]);
            i += 2;
            continue;
        }
        if c != '$' {
            push(&mut text, &mut len, c);
            i += 1;
            continue;
        }
        // $N
        let mut j = i + 1;
        if j < chars.len() && chars[j].is_ascii_digit() {
            let mut n = 0u32;
            while j < chars.len() && chars[j].is_ascii_digit() {
                n = n * 10 + chars[j].to_digit(10).unwrap();
                j += 1;
            }
            stops.push((n, len, 0));
            i = j;
            continue;
        }
        if j < chars.len() && chars[j] == '{' {
            j += 1;
            let mut n: Option<u32> = None;
            let start = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                n = Some(n.unwrap_or(0) * 10 + chars[j].to_digit(10).unwrap());
                j += 1;
            }
            // find the matching '}'
            let mut depth = 1;
            let mut k = j;
            while k < chars.len() {
                match chars[k] {
                    '\\' => k += 1,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            let inner: String = chars[j..k.min(chars.len())].iter().collect();
            let body = if let Some(rest) = inner.strip_prefix(':') {
                parse_snippet(rest).text
            } else if let Some(rest) = inner.strip_prefix('|') {
                rest.trim_end_matches('|')
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .to_string()
            } else {
                String::new()
            };
            match n {
                Some(n) => {
                    let bl = body.chars().count();
                    stops.push((n, len, bl));
                    text.push_str(&body);
                    len += bl;
                }
                None => {
                    // a variable (${TM_FILENAME:default}): use the default
                    let _ = start;
                    let d = inner.split_once(':').map(|(_, d)| d).unwrap_or("");
                    text.push_str(d);
                    len += d.chars().count();
                }
            }
            i = k + 1;
            continue;
        }
        // $VARIABLE: drop it
        while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
            j += 1;
        }
        if j == i + 1 {
            push(&mut text, &mut len, '$');
            i += 1;
        } else {
            i = j;
        }
    }
    // order: 1, 2, …, then 0 last
    stops.sort_by_key(|s| (s.0 == 0, s.0));
    stops.dedup_by_key(|s| s.0);
    Snippet { text, stops }
}

/// The open completion popup.
#[derive(Debug, Clone)]
pub struct Completion {
    pub path: String,
    /// Char offset where the word being completed starts.
    pub anchor: usize,
    pub items: Vec<Item>,
    pub filtered: Vec<(usize, Vec<usize>)>,
    pub selected: usize,
    pub scroll: usize,
    pub incomplete: bool,
    pub manual: bool,
    /// Screen rect of the item rows (for clicks).
    pub rows_rect: Option<Rect>,
}

/// An active snippet: remaining tab stops (absolute char offset, length).
#[derive(Debug, Clone)]
pub struct SnippetSession {
    pub path: String,
    pub stops: Vec<(usize, usize)>,
    /// Document length (chars) when the stops were last positioned; edits
    /// in the current stop shift the later ones by the difference.
    pub doc_len: usize,
}

/// Plain-text lines from markdown; fenced code is marked with its language.
pub fn markdown_lines(md: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut code: Option<String> = None;
    for line in md.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("```") {
            code = match code {
                Some(_) => None,
                None => Some(rest.trim().to_string()),
            };
            continue;
        }
        if code.is_some() {
            out.push((line.to_string(), code.clone()));
        } else {
            let plain = t.trim_start_matches('#').trim_start();
            let plain = plain.replace("**", "").replace('`', "");
            out.push((plain, None));
        }
    }
    while out.last().is_some_and(|l| l.0.trim().is_empty()) {
        out.pop();
    }
    out
}

impl App {
    pub fn schedule(&self, t: Timer, d: Duration) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(d).await;
            let _ = tx.send(Msg::Timer(t));
        });
    }

    pub fn on_timer(&mut self, t: Timer) {
        match t {
            Timer::Completion(g) if g == self.comp_gen => {
                if let Some(manual) = self.comp_due.take() {
                    self.request_completion(manual);
                }
            }
            Timer::Resolve(g) if g == self.comp_gen => self.request_resolve(),
            other => self.on_timer_hover(other),
        }
    }

    fn word_start(&self) -> Option<usize> {
        let b = self.current_buffer()?;
        let mut p = b.cursor.pos;
        let line_start = b.rope.line_to_char(b.rope.char_to_line(p));
        while p > line_start && is_ident(b.rope.char(p - 1)) {
            p -= 1;
        }
        Some(p)
    }

    fn in_string_or_comment(&mut self) -> bool {
        let Some(p) = self.current_path() else {
            return false;
        };
        let Some(b) = self.buffers.get_mut(&p) else {
            return false;
        };
        let (line, col) = b.cursor_line_col();
        let text = cursor::line_text(&b.rope, line);
        let byte: usize = text.chars().take(col).map(|c| c.len_utf8()).sum();
        let crate::editor::buffer::Buffer { rope, hl, .. } = b;
        hl.in_string_or_comment(line, byte, |k| {
            if k < rope.len_lines() {
                rope.line(k).to_string()
            } else {
                String::new()
            }
        })
    }

    /// After a typed character: maybe trigger completion.
    pub fn typed(&mut self, c: char) {
        let Some(path) = self.current_path() else {
            return;
        };
        let Some(&srv) = self.lsp.docs.get(&path) else {
            return;
        };
        let s = &self.lsp.reg.servers[srv];
        if !s.caps["completionProvider"].is_object() {
            return;
        }
        let trigger = s.trigger_chars().iter().any(|t| t.ends_with(c));
        if !is_ident(c) && !trigger {
            return;
        }
        if let Some(comp) = &self.completion
            && is_ident(c)
            && !comp.incomplete
        {
            return; // refiltered locally in `completion_after_edit`
        }
        if self.in_string_or_comment() {
            return;
        }
        self.schedule_completion(false);
    }

    pub fn schedule_completion(&mut self, manual: bool) {
        self.comp_gen += 1;
        self.comp_due = Some(manual);
        if manual {
            self.request_completion(true);
            self.comp_due = None;
        } else {
            self.schedule(Timer::Completion(self.comp_gen), TRIGGER_DELAY);
        }
    }

    fn request_completion(&mut self, manual: bool) {
        let Some(path) = self.current_path() else {
            return;
        };
        let Some(&srv) = self.lsp.docs.get(&path) else {
            return;
        };
        self.lsp_sync();
        let uri = path_to_uri(&self.abs_path(&path));
        let Some((line, col, _)) = self.cursor_lsp_pos(&path) else {
            return;
        };
        let trigger = self.current_buffer().and_then(|b| {
            let p = b.cursor.pos;
            (p > 0).then(|| b.rope.char(p - 1))
        });
        let s = &mut self.lsp.reg.servers[srv];
        if !s.initialized {
            return;
        }
        if let Some((osrv, id)) = self.comp_inflight.take()
            && osrv == srv
        {
            s.pending.remove(&id);
            s.send(crate::lsp::transport::cancel(id));
        }
        let is_trigger = trigger
            .is_some_and(|c| !is_ident(c) && s.trigger_chars().iter().any(|t| t.ends_with(c)));
        let context = if is_trigger && !manual {
            json!({"triggerKind": 2, "triggerCharacter": trigger.unwrap().to_string()})
        } else {
            json!({"triggerKind": 1})
        };
        let id = s.request(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": col}, "context": context}),
            Pending::Completion(path.clone(), self.comp_gen),
        );
        self.comp_inflight = Some((srv, id));
        self.comp_manual = manual;
    }

    pub fn on_completion_response(&mut self, path: String, generation: u64, result: Value) {
        self.comp_inflight = None;
        if generation != self.comp_gen
            || self.current_path().as_deref() != Some(&path)
            || !self.editing
        {
            return;
        }
        let (items, incomplete) = match &result {
            Value::Array(a) => (a.clone(), false),
            Value::Object(o) => (
                o.get("items")
                    .and_then(|i| i.as_array())
                    .cloned()
                    .unwrap_or_default(),
                o.get("isIncomplete")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false),
            ),
            _ => (Vec::new(), false),
        };
        let items: Vec<Item> = items.iter().filter_map(Item::from_json).collect();
        let manual = self.comp_manual;
        self.open_completion(path, items, incomplete, manual);
    }

    /// Show the popup for `items` (also used by tests).
    pub fn open_completion(
        &mut self,
        path: String,
        items: Vec<Item>,
        incomplete: bool,
        manual: bool,
    ) {
        let Some(anchor) = self.word_start() else {
            return;
        };
        let mut c = Completion {
            path,
            anchor,
            items,
            filtered: Vec::new(),
            selected: 0,
            scroll: 0,
            incomplete,
            manual,
            rows_rect: None,
        };
        let word = self.current_word(anchor);
        c.filtered = filter(&c.items, &word);
        if c.filtered.is_empty() {
            self.completion = None;
            return;
        }
        self.completion = Some(c);
        self.comp_docs = None;
        self.schedule(Timer::Resolve(self.comp_gen), RESOLVE_DELAY);
        self.needs_render = true;
    }

    fn current_word(&self, anchor: usize) -> String {
        let Some(b) = self.current_buffer() else {
            return String::new();
        };
        let p = b.cursor.pos;
        if p < anchor {
            return String::new();
        }
        b.rope.slice(anchor..p).to_string()
    }

    /// Re-filter after an edit or a move; close when the cursor left the word.
    pub fn completion_after_change(&mut self) {
        let Some(c) = &self.completion else { return };
        let anchor = c.anchor;
        let valid = self.current_buffer().is_some_and(|b| {
            let p = b.cursor.pos;
            p >= anchor
                && b.rope.char_to_line(p) == b.rope.char_to_line(anchor.min(b.rope.len_chars()))
                && b.rope.slice(anchor..p).chars().all(is_ident)
                && b.cursor.selection().is_none()
        }) && self.current_path().as_deref() == Some(&c.path);
        if !valid {
            self.close_completion();
            return;
        }
        let word = self.current_word(anchor);
        let c = self.completion.as_mut().expect("open");
        if c.incomplete {
            let manual = c.manual;
            self.schedule_completion(manual);
            return;
        }
        c.filtered = filter(&c.items, &word);
        c.selected = 0;
        c.scroll = 0;
        if c.filtered.is_empty() {
            self.close_completion();
        } else {
            self.comp_docs = None;
            self.schedule(Timer::Resolve(self.comp_gen), RESOLVE_DELAY);
        }
    }

    pub fn close_completion(&mut self) {
        self.completion = None;
        self.comp_docs = None;
        self.comp_due = None;
        self.comp_gen += 1;
    }

    fn select_item(&mut self, delta: isize) {
        let Some(c) = self.completion.as_mut() else {
            return;
        };
        let n = c.filtered.len() as isize;
        c.selected = ((c.selected as isize + delta).rem_euclid(n)) as usize;
        if c.selected < c.scroll {
            c.scroll = c.selected;
        } else if c.selected >= c.scroll + MAX_ROWS {
            c.scroll = c.selected + 1 - MAX_ROWS;
        }
        self.comp_docs = None;
        self.comp_gen += 1;
        self.schedule(Timer::Resolve(self.comp_gen), RESOLVE_DELAY);
    }

    fn request_resolve(&mut self) {
        let Some(c) = &self.completion else { return };
        let Some(&(idx, _)) = c.filtered.get(c.selected) else {
            return;
        };
        let item = &c.items[idx];
        if let Some(d) = &item.documentation {
            self.comp_docs = Some((idx, d.clone()));
            self.needs_render = true;
            return;
        }
        let Some(&srv) = self.lsp.docs.get(&c.path) else {
            return;
        };
        let s = &mut self.lsp.reg.servers[srv];
        if !s.caps["completionProvider"]["resolveProvider"]
            .as_bool()
            .unwrap_or(false)
        {
            return;
        }
        let raw = item.raw.clone();
        let path = c.path.clone();
        s.request(
            "completionItem/resolve",
            raw,
            Pending::Resolve(path, self.comp_gen),
        );
    }

    pub fn on_resolve_response(&mut self, generation: u64, result: Value) {
        if generation != self.comp_gen {
            return;
        }
        let Some(c) = self.completion.as_mut() else {
            return;
        };
        let Some(&(idx, _)) = c.filtered.get(c.selected) else {
            return;
        };
        if let Some(it) = Item::from_json(&result) {
            let old = &mut c.items[idx];
            if old.detail.is_none() {
                old.detail = it.detail;
            }
            if old.additional.is_empty() {
                old.additional = it.additional;
            }
            old.documentation = it.documentation.clone();
            if let Some(d) = it.documentation {
                self.comp_docs = Some((idx, d));
            }
        }
        self.needs_render = true;
    }

    /// Keys while the popup is open (↑/↓ wrap, Enter/Tab accept, Esc).
    pub fn on_popup_key(&mut self, k: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        if self.on_hover_key(k) {
            return true;
        }
        if self.completion.is_none() {
            if k.code == KeyCode::Esc && self.lsp.diag_full {
                self.lsp.diag_full = false;
                return true;
            }
            return false;
        }
        if k.modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && k.code != KeyCode::Char(' ')
        {
            return false;
        }
        match k.code {
            KeyCode::Up => self.select_item(-1),
            KeyCode::Down => self.select_item(1),
            KeyCode::PageUp => self.select_item(-(MAX_ROWS as isize)),
            KeyCode::PageDown => self.select_item(MAX_ROWS as isize),
            KeyCode::Enter | KeyCode::Tab => self.accept_completion(),
            KeyCode::Esc => self.close_completion(),
            _ => return false,
        }
        self.needs_render = true;
        true
    }

    fn lsp_range_to_chars(
        &self,
        path: &str,
        enc: Encoding,
        a: (u32, u32),
        b: (u32, u32),
    ) -> Option<(usize, usize)> {
        let buf = self.buffers.get(path)?;
        let conv = |(l, c): (u32, u32)| -> usize {
            let l = (l as usize).min(buf.rope.len_lines().saturating_sub(1));
            let text = cursor::line_text(&buf.rope, l);
            buf.rope.line_to_char(l) + lsp_col_to_char(&text, c, enc)
        };
        Some((conv(a), conv(b)))
    }

    /// Accept the selected item: textEdit or the word replaced by
    /// insertText/label, then additionalTextEdits, as one undo step.
    pub fn accept_completion(&mut self) {
        let Some(c) = self.completion.take() else {
            return;
        };
        self.comp_docs = None;
        self.comp_gen += 1;
        let Some(&(idx, _)) = c.filtered.get(c.selected) else {
            return;
        };
        let item = c.items[idx].clone();
        let path = c.path.clone();
        let enc = self
            .lsp
            .docs
            .get(&path)
            .map(|&i| self.lsp.reg.servers[i].enc)
            .unwrap_or_default();
        let Some(cur) = self.current_buffer().map(|b| b.cursor.pos) else {
            return;
        };
        let (start, new_text) = match &item.text_edit {
            Some((a, b, t)) => {
                let (s, _e) = self
                    .lsp_range_to_chars(&path, enc, *a, *b)
                    .unwrap_or((c.anchor, cur));
                (s.min(cur), t.clone())
            }
            None => (
                c.anchor,
                item.insert_text
                    .clone()
                    .unwrap_or_else(|| item.label.clone()),
            ),
        };
        let snippet = if item.snippet {
            parse_snippet(&new_text)
        } else {
            Snippet {
                text: new_text,
                stops: Vec::new(),
            }
        };
        let mut ranges = vec![(start, cur, snippet.text.clone())];
        for (a, b, t) in &item.additional {
            if let Some((s, e)) = self.lsp_range_to_chars(&path, enc, *a, *b)
                && (e <= start || s >= cur)
            {
                ranges.push((s, e, t.clone()));
            }
        }
        let Some(b) = self.buffers.get_mut(&path) else {
            return;
        };
        let end = b.replace_many(ranges, 0);
        let text_start = end - snippet.text.chars().count();
        // Snippet tab stops: put the cursor on the first, select its placeholder.
        let stops: Vec<(usize, usize)> = snippet
            .stops
            .iter()
            .map(|&(_, off, len)| (text_start + off, len))
            .collect();
        if let Some(&(p, len)) = stops.first() {
            b.cursor = crate::editor::cursor::Cursor {
                pos: p + len,
                anchor: (len > 0).then_some(p),
                goal: None,
            };
            let rest: Vec<(usize, usize)> = stops[1..].to_vec();
            let doc_len = b.rope.len_chars();
            self.snippet = (!rest.is_empty()).then(|| SnippetSession {
                path: path.clone(),
                stops: rest,
                doc_len,
            });
        }
        b.undo.break_group();
        self.edited();
    }

    /// Tab inside a snippet: jump to the next tab stop.
    pub fn snippet_next(&mut self) -> bool {
        let Some(mut s) = self.snippet.take() else {
            return false;
        };
        if self.current_path().as_deref() != Some(&s.path) || s.stops.is_empty() {
            return false;
        }
        let now_len = self
            .current_buffer()
            .map(|b| b.rope.len_chars())
            .unwrap_or(s.doc_len);
        let delta = now_len as isize - s.doc_len as isize;
        for st in &mut s.stops {
            st.0 = (st.0 as isize + delta).max(0) as usize;
        }
        s.doc_len = now_len;
        let (p, len) = s.stops.remove(0);
        if let Some(b) = self.current_buffer_mut() {
            let p = p.min(b.rope.len_chars());
            b.cursor = crate::editor::cursor::Cursor {
                pos: (p + len).min(b.rope.len_chars()),
                anchor: (len > 0).then_some(p),
                goal: None,
            };
        }
        if !s.stops.is_empty() {
            self.snippet = Some(s);
        }
        self.reveal_cursor = true;
        self.needs_render = true;
        true
    }

    // ------------------------------------------------------------------
    // Rendering
    // ------------------------------------------------------------------

    pub fn render_completion(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(c) = self.completion.clone() else {
            return;
        };
        let Some((cx, cy)) = self.cursor_screen() else {
            return;
        };
        let t = self.theme.clone();
        let word_w = self.current_word(c.anchor).width() as u16;
        let ax = cx.saturating_sub(word_w);
        let n = c.filtered.len().min(MAX_ROWS);
        let h = n as u16 + 2;
        // Widest row: icon (2) + gap + label + gap + selected detail.
        let sel_detail = c
            .filtered
            .get(c.selected)
            .and_then(|(i, _)| c.items[*i].detail.clone())
            .unwrap_or_default();
        let label_w = c
            .filtered
            .iter()
            .map(|(i, _)| c.items[*i].label.width())
            .max()
            .unwrap_or(0) as u16;
        let want = 4
            + 3
            + label_w
            + if sel_detail.is_empty() {
                0
            } else {
                2 + sel_detail.width() as u16
            };
        let w = want.clamp(MIN_W, MAX_W).min(area.width);
        let bottom = area.height.saturating_sub(2); // keep the separator and bar
        let y = if cy + 1 + h <= bottom {
            cy + 1
        } else {
            cy.saturating_sub(h)
        };
        let x = ax.saturating_sub(1).min(area.width.saturating_sub(w));
        let rect = Rect::new(x, y, w, h);
        let inner = crate::ui::popup::frame(buf, rect, &t);
        for (row, (idx, hl)) in c.filtered.iter().skip(c.scroll).take(MAX_ROWS).enumerate() {
            let it = &c.items[*idx];
            let ry = inner.y + row as u16;
            let selected = c.scroll + row == c.selected;
            let bg = if selected { t.accent_900 } else { t.surface };
            crate::ui::set_bg(
                buf,
                Rect::new(rect.x + 1, ry, rect.width.saturating_sub(2), 1),
                bg,
            );
            let (icon, ic) = kind_icon(it.kind, &t);
            crate::ui::put(
                buf,
                inner.x,
                ry,
                icon,
                Style::default().fg(ic).bg(bg),
                inner.right(),
            );
            let lx = inner.x + 3;
            let mut detail_w = 0u16;
            if selected && let Some(d) = &it.detail {
                let avail = inner
                    .right()
                    .saturating_sub(lx + it.label.width() as u16 + 2);
                let dw = (d.width() as u16).min(avail);
                if dw > 3 {
                    detail_w = dw;
                    crate::ui::put_trunc(
                        buf,
                        inner.right() - dw,
                        ry,
                        d,
                        Style::default().fg(t.dim).bg(bg),
                        dw,
                    );
                }
            }
            let max_x = inner
                .right()
                .saturating_sub(if detail_w > 0 { detail_w + 1 } else { 0 });
            let mut x = lx;
            for (ci, ch) in it.label.chars().enumerate() {
                let st = if hl.contains(&ci) {
                    Style::default()
                        .fg(t.accent)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(t.text).bg(bg)
                };
                let s = ch.to_string();
                if x + s.width() as u16 > max_x {
                    break;
                }
                x = crate::ui::put(buf, x, ry, &s, st, max_x);
            }
        }
        if let Some(cm) = self.completion.as_mut() {
            cm.rows_rect = Some(Rect::new(rect.x, inner.y, rect.width, n as u16));
        }
        // Docs panel: right of the list, or below it.
        if let Some((_, doc)) = self.comp_docs.clone() {
            self.render_docs(buf, area, rect, &doc);
        }
    }

    fn render_docs(&mut self, buf: &mut TBuf, area: Rect, list: Rect, md: &str) {
        let t = self.theme.clone();
        let lines = markdown_lines(md);
        let mut wrapped: Vec<(String, Option<String>)> = Vec::new();
        for (l, code) in lines {
            if code.is_some() {
                wrapped.push((l, code));
            } else {
                for w in crate::ui::popup::wrap(&l, 36) {
                    wrapped.push((w, None));
                }
            }
        }
        let wrapped: Vec<_> = wrapped.into_iter().take(10).collect();
        let w = (wrapped.iter().map(|l| l.0.width()).max().unwrap_or(0) as u16 + 4).clamp(12, 40);
        let h = wrapped.len() as u16 + 2;
        let bottom = area.height.saturating_sub(2);
        let rect = if list.right() + w <= area.width {
            Rect::new(
                list.right(),
                list.y,
                w,
                h.min(bottom.saturating_sub(list.y)),
            )
        } else if list.bottom() + h <= bottom {
            Rect::new(list.x, list.bottom(), w, h)
        } else {
            Rect::new(list.x, list.y.saturating_sub(h), w, h)
        };
        let inner = crate::ui::popup::frame(buf, rect, &t);
        self.draw_md_lines(buf, inner, &wrapped);
    }

    /// Draw markdown-as-text lines; fenced code gets syntax colors.
    pub fn draw_md_lines(&self, buf: &mut TBuf, inner: Rect, lines: &[(String, Option<String>)]) {
        let t = self.theme.clone();
        let mut caches: std::collections::HashMap<String, (crate::syntax::LineCache, Vec<String>)> =
            Default::default();
        // Pre-collect code lines per language for highlighting.
        for (l, code) in lines {
            if let Some(lang) = code {
                let e = caches.entry(lang.clone()).or_insert_with(|| {
                    let syn = crate::syntax::Syntax::get()
                        .for_path(&format!("x.{}", if lang.is_empty() { "txt" } else { lang }));
                    (crate::syntax::LineCache::new(syn, 0), Vec::new())
                });
                e.1.push(format!("{l}\n"));
            }
        }
        for (c, ls) in caches.values_mut() {
            c.fit(ls.len());
        }
        let mut counters: std::collections::HashMap<String, usize> = Default::default();
        for (row, (l, code)) in lines.iter().enumerate().take(inner.height as usize) {
            let y = inner.y + row as u16;
            match code {
                Some(lang) => {
                    let k = counters.entry(lang.clone()).or_insert(0);
                    let (cache, ls) = caches.get_mut(lang).expect("cache");
                    let spans = cache.spans(*k, |i| ls.get(i).cloned().unwrap_or_default());
                    *k += 1;
                    crate::ui::diff_view::draw_code(
                        buf,
                        inner.x,
                        y,
                        inner.width,
                        l,
                        &spans,
                        0,
                        t.surface,
                        &t,
                        self.cfg.tab_width,
                    );
                }
                None => {
                    crate::ui::put_trunc(
                        buf,
                        inner.x,
                        y,
                        l,
                        Style::default().fg(t.text).bg(t.surface),
                        inner.width,
                    );
                }
            }
        }
    }

    /// A click inside the popup accepts the clicked item.
    pub fn mouse_down_popup(&mut self, x: u16, y: u16, _m: crossterm::event::KeyModifiers) -> bool {
        if self.picker.is_some() {
            return self.mouse_down_picker(x, y);
        }
        let Some(c) = &self.completion else {
            return false;
        };
        let Some(r) = c.rows_rect else { return false };
        if x >= r.x && x < r.right() && y >= r.y && y < r.bottom() {
            let idx = c.scroll + (y - r.y) as usize;
            if idx < c.filtered.len() {
                self.completion.as_mut().unwrap().selected = idx;
                self.accept_completion();
            }
            return true;
        }
        false
    }

    pub fn scroll_popup(&mut self, up: bool) -> bool {
        if self.completion.is_some() {
            self.select_item(if up { -1 } else { 1 });
            return true;
        }
        self.scroll_hover(up)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, sort: Option<&str>) -> Item {
        Item::from_json(&json!({"label": label, "sortText": sort})).unwrap()
    }

    #[test]
    fn subsequence_matches() {
        assert_eq!(subsequence("pf", "Printf"), Some(vec![0, 5]));
        assert_eq!(subsequence("PRN", "Println"), Some(vec![0, 1, 3]));
        assert_eq!(subsequence("x", "Println"), None);
        assert_eq!(subsequence("", "a"), Some(vec![]));
    }

    #[test]
    fn ranking() {
        let items = vec![
            item("Sprintf", Some("1")),
            item("Println", Some("3")),
            item("Printf", Some("2")),
            item("print", Some("2")),
        ];
        let order: Vec<&str> = filter(&items, "pr")
            .iter()
            .map(|(i, _)| items[*i].label.as_str())
            .collect();
        // prefix matches first (by sortText, then length), then Sprintf
        assert_eq!(order, vec!["print", "Printf", "Println", "Sprintf"]);
        let order: Vec<&str> = filter(&items, "")
            .iter()
            .map(|(i, _)| items[*i].label.as_str())
            .collect();
        assert_eq!(order[0], "Sprintf");
        // filterText is used for matching
        let mut it = item("→ fooBar", None);
        it.filter_text = Some("fooBar".into());
        assert_eq!(filter(&[it], "foo").len(), 1);
    }

    #[test]
    fn snippets() {
        let s = parse_snippet("Printf(${1})");
        assert_eq!(s.text, "Printf()");
        assert_eq!(s.stops, vec![(1, 7, 0)]);
        let s = parse_snippet("for ${1:i} := 0; $1 < ${2:n}; $1++ {\n\t$0\n}");
        assert_eq!(s.text, "for i := 0;  < n; ++ {\n\t\n}");
        assert_eq!(s.stops[0], (1, 4, 1));
        assert_eq!(s.stops[1].0, 2);
        assert_eq!(s.stops.last().unwrap().0, 0);
        let s = parse_snippet("${1|a,b|} \\$x $TM_FILENAME");
        assert_eq!(s.text, "a $x ");
    }

    #[test]
    fn markdown() {
        let l = markdown_lines("# Title\n**bold** `x`\n\n```go\nfmt.Println()\n```\n");
        assert_eq!(l[0], ("Title".to_string(), None));
        assert_eq!(l[1].0, "bold x");
        assert_eq!(l[3], ("fmt.Println()".to_string(), Some("go".to_string())));
    }

    #[test]
    fn icons() {
        let t = Theme::new(&Default::default(), true);
        assert_eq!(kind_icon(3, &t).0, "ƒ");
        assert_eq!(kind_icon(22, &t).0, "◈");
        assert_eq!(kind_icon(9, &t).0, "{}");
        assert_eq!(kind_icon(99, &t).0, "•");
    }
}
