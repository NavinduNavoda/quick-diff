//! Diff pane: title row, unified and split rows, directory listing.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::tree::status_color;
use super::{bold, fg, put, put_trunc, set_bg};
use crate::app::{App, Content, DRow, Focus, Hit};
use crate::config::ViewMode;
use crate::diff::model::{DiffOp, OpKind};
use crate::edit::CodeGeom;
use crate::git::status::Status;
use crate::syntax::{Span, Tok};
use crate::theme::Theme;

pub const NUM_W: u16 = 5;
pub const SIGN_W: u16 = 3;

/// Gutter widths for the current layout: (old no, new no) columns.
/// Gutter widths: (old no, new no) columns. The old column is hidden in
/// tiny layouts, and for unchanged files (both numbers would be equal).
pub fn gutter(app: &App) -> (u16, u16) {
    if !app.cfg.line_numbers {
        return (0, 0);
    }
    let unchanged = app
        .current_path()
        .and_then(|p| app.info(&p))
        .is_some_and(|i| i.status == Status::Clean);
    let hide_old = app.layout().tiny || unchanged;
    (if hide_old { 0 } else { NUM_W }, NUM_W)
}

pub fn tok_color(t: &Theme, tok: Tok) -> Color {
    match tok {
        Tok::Text => t.text,
        Tok::Keyword => t.accent_400,
        Tok::Function => t.accent_300,
        Tok::Str => t.str_,
        Tok::Number => t.modc,
        Tok::Comment => t.dim,
    }
}

/// Draw a code line with horizontal scroll and tab expansion. Returns the
/// display column of each char boundary is not needed here; the editor uses
/// `display_col`.
#[allow(clippy::too_many_arguments)]
pub fn draw_code(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    text: &str,
    spans: &[Span],
    scroll_x: usize,
    bg: Color,
    t: &Theme,
    tab: usize,
) {
    let mut col = 0usize;
    let end = scroll_x + width as usize;
    let mut si = 0usize;
    for (bi, g) in text.grapheme_indices(true) {
        if col >= end {
            break;
        }
        while si < spans.len() && spans[si].1 as usize <= bi {
            si += 1;
        }
        let tok = spans
            .get(si)
            .filter(|s| (s.0 as usize) <= bi)
            .map(|s| s.2)
            .unwrap_or(Tok::Text);
        let style = Style::default().fg(tok_color(t, tok)).bg(bg);
        if g == "\t" {
            for _ in 0..tab {
                if col >= scroll_x && col < end {
                    let cx = x + (col - scroll_x) as u16;
                    put(buf, cx, y, " ", style, cx + 1);
                }
                col += 1;
            }
            continue;
        }
        // control characters show as one-column symbols (see `safe_grapheme`)
        let w = super::grapheme_cols(g);
        if w == 0 {
            continue;
        }
        if col >= scroll_x && col + w <= end {
            let cx = x + (col - scroll_x) as u16;
            put(buf, cx, y, g, style, cx + w as u16);
        }
        col += w;
    }
}

fn title(app: &mut App, buf: &mut Buffer, r: Rect) {
    let t = app.theme.clone();
    let l = app.layout();
    let focused = app.focus == Focus::Diff;
    let tc = if focused { t.accent } else { t.dim };
    let Some(sel) = app.selected else { return };
    let node = app.tree.nodes[sel].clone();
    // Right side first, so the path can be truncated to fit.
    let mut right: Vec<(String, Style, Option<Hit>)> = Vec::new();
    let sep = || ("  ".to_string(), Style::default(), None);
    if let Some((ln, col)) = app.edit_position() {
        right.push((format!("Ln {ln}, Col {col}"), fg(t.dim), None));
        right.push(sep());
    }
    let (status, add, del) = if node.is_dir {
        let (a, d) = app.dir_totals(sel);
        (None, a, d)
    } else {
        let info = app.info(&node.path);
        (
            Some(info.map(|i| i.status).unwrap_or(Status::Clean)),
            info.map(|i| i.add).unwrap_or(0),
            info.map(|i| i.del).unwrap_or(0),
        )
    };
    let changed = status.is_some_and(|s| s.changed()) || (node.is_dir && (add + del) > 0);
    if changed {
        right.push((format!("+{add}"), fg(t.add), None));
        right.push((" ".into(), Style::default(), None));
        right.push((format!("−{del}"), fg(t.del), None));
        let binary = app.info(&node.path).is_some_and(|i| i.binary);
        if !l.narrow && !node.is_dir && !binary {
            right.push(sep());
            let label = match app.view_mode {
                ViewMode::Unified => "unified [s]",
                ViewMode::Split => "split [s]",
            };
            right.push((label.into(), fg(t.dim), Some(Hit::ViewToggle)));
        }
    }
    if matches!(right.last(), Some((s, _, _)) if s == "  ") {
        right.pop();
    }
    let rw: u16 = right.iter().map(|(s, _, _)| s.width() as u16).sum();
    let rx = r.right().saturating_sub(1 + rw);
    let mut cx = rx;
    for (s, st, hit) in right {
        let nx = put(buf, cx, r.y, &s, st, r.right());
        if let Some(h) = hit {
            app.hits.push((Rect::new(cx, r.y, nx - cx, 1), h));
        }
        cx = nx;
    }
    // Left: path, status word, dirty marker.
    let name = if l.tiny {
        node.name.clone()
    } else {
        node.path.clone()
    };
    let name = if node.is_dir {
        format!("{name}/")
    } else {
        name
    };
    let mut status_part: Vec<(String, Style)> = Vec::new();
    if let Some(s) = status {
        status_part.push((s.word().to_string(), fg(status_color(&t, s))));
        if app.is_dirty(&node.path) {
            status_part.push((" ●".into(), fg(t.modc)));
        }
    }
    let sw: u16 = status_part
        .iter()
        .map(|(s, _)| s.width() as u16)
        .sum::<u16>()
        + 2;
    let avail = rx.saturating_sub(r.x + 2).saturating_sub(sw);
    let mut x = put_trunc(buf, r.x + 1, r.y, &name, bold(tc), avail.max(4));
    if !status_part.is_empty() {
        x += 2;
        for (s, st) in status_part {
            x = put(buf, x, r.y, &s, st, rx.saturating_sub(1));
        }
    }
}

pub fn render(app: &mut App, buf: &mut Buffer, r: Rect) {
    if r.height == 0 || r.width < 4 {
        return;
    }
    let t = app.theme.clone();
    title(app, buf, r);
    let mut top = r.y + 1;
    if app.conflict_banner() {
        put(
            buf,
            r.x + 1,
            top,
            "File changed on disk — [r]eload  [k]eep mine",
            fg(t.modc),
            r.right(),
        );
        top += 1;
    }
    let mut body = Rect::new(r.x, top, r.width, r.bottom().saturating_sub(top));
    if body.height == 0 {
        return;
    }
    // A scrollbar takes the last column when the content is taller than the
    // view; the content is drawn one column narrower.
    if app.scrollbar_needed() && body.width > 8 {
        body.width -= 1;
        app.render_scrollbar(buf, body.right(), body.y, body.height);
    }
    match app.view.content.clone() {
        Content::Message(m) => {
            if !m.is_empty() {
                let w = m.width() as u16;
                let x = body.x + body.width.saturating_sub(w) / 2;
                let y = body.y + body.height / 2;
                put(buf, x, y, &m, fg(t.dim), body.right());
            }
        }
        Content::Dir { entries, node } => render_dir(app, buf, body, node, &entries),
        Content::File { path, deleted, .. } => {
            if app.view.split {
                render_split(app, buf, body, &path);
            } else {
                render_unified(app, buf, body, &path, deleted);
            }
        }
    }
}

fn render_dir(app: &mut App, buf: &mut Buffer, body: Rect, node: usize, entries: &[String]) {
    let t = app.theme.clone();
    let base = &app.tree.nodes[node].path;
    let prefix = if base.is_empty() {
        String::new()
    } else {
        format!("{base}/")
    };
    let mut lines: Vec<Option<&String>> = vec![None];
    lines.extend(entries.iter().map(Some));
    for (i, e) in lines
        .iter()
        .skip(app.scroll_y)
        .take(body.height as usize)
        .enumerate()
    {
        let y = body.y + i as u16;
        match e {
            None => {
                let msg = if entries.is_empty() {
                    "nothing changed under this folder"
                } else {
                    "changed under this folder"
                };
                put(buf, body.x + 1, y, msg, fg(t.dim), body.right());
            }
            Some(p) => {
                let idx = app.scroll_y + i - 1;
                if idx == app.dir_cursor {
                    let bg = if app.focus == Focus::Diff {
                        t.accent_900
                    } else {
                        t.sel_dim
                    };
                    set_bg(buf, Rect::new(body.x, y, body.width, 1), bg);
                }
                let info = app
                    .files
                    .get(*p)
                    .cloned()
                    .unwrap_or_else(crate::git::status::FileInfo::clean);
                let sc = status_color(&t, info.status);
                let x = put(
                    buf,
                    body.x + 1,
                    y,
                    info.status.letter(),
                    fg(sc),
                    body.right(),
                );
                let counts_w = 10u16;
                let rel = p.strip_prefix(&prefix).unwrap_or(p);
                let avail = body.right().saturating_sub(x + 2 + counts_w + 1);
                put_trunc(buf, x + 2, y, rel, fg(sc), avail);
                let cx = body.right().saturating_sub(1 + counts_w);
                let a = format!("{:>5}", format!("+{}", info.add));
                let d = format!("{:>5}", format!("−{}", info.del));
                let nx = put(buf, cx, y, &a, fg(t.add), body.right());
                put(buf, nx, y, &d, fg(t.del), body.right());
                app.hits.push((
                    Rect::new(body.x, y, body.width, 1),
                    Hit::DirEntry((*p).clone()),
                ));
            }
        }
    }
}

fn row_bg(t: &Theme, k: OpKind, file_changed: bool) -> Color {
    match k {
        OpKind::Add if file_changed => t.add_bg,
        OpKind::Del => t.del_bg,
        _ => t.bg,
    }
}

fn render_unified(app: &mut App, buf: &mut Buffer, body: Rect, path: &str, deleted: bool) {
    let t = app.theme.clone();
    let (ow, nw) = gutter(app);
    let code_x = body.x + ow + nw + 1 + SIGN_W;
    let code_w = body.right().saturating_sub(code_x);
    let tab = app.cfg.tab_width;
    app.geom = Some(CodeGeom {
        body_y: body.y,
        body_h: body.height,
        code_x,
        code_w,
        side_x: body.x,
    });
    let rows: Vec<DRow> = app
        .view
        .rows
        .iter()
        .skip(app.scroll_y)
        .take(body.height as usize)
        .copied()
        .collect();
    let changed = app.file_changed(path);
    for (i, row) in rows.into_iter().enumerate() {
        let y = body.y + i as u16;
        let line = Rect::new(body.x, y, body.width, 1);
        match row {
            DRow::Blank => {}
            DRow::Header(h) => {
                set_bg(buf, line, t.accent_900);
                let text = app.hunk_header(h);
                put(
                    buf,
                    body.x + 1,
                    y,
                    &text,
                    Style::default().fg(t.accent_300).bg(t.accent_900),
                    body.right(),
                );
            }
            DRow::Line(oi) | DRow::Split(Some(oi), _) => {
                let Some(op) = app.op(oi) else { continue };
                let kind = if deleted { OpKind::Del } else { op.kind };
                let bg = app.line_bg(op, row_bg(&t, kind, changed || deleted));
                set_bg(buf, line, bg);
                let num = Style::default().fg(t.lineno).bg(bg);
                if ow > 0
                    && let Some(n) = op.old_no
                {
                    put(buf, body.x, y, &format!("{n:>5}"), num, body.x + ow);
                }
                if nw > 0
                    && let Some(n) = op.new_no
                {
                    put(
                        buf,
                        body.x + ow,
                        y,
                        &format!("{n:>5}"),
                        num,
                        body.x + ow + nw,
                    );
                    app.draw_diag_marker(buf, body.x + ow, y, n, bg);
                }
                let sx = body.x + ow + nw + 1;
                let (sign, sc) = match kind {
                    OpKind::Add if changed => (" + ", t.add),
                    OpKind::Del => (" − ", t.del),
                    _ => ("   ", t.dim),
                };
                put(
                    buf,
                    sx,
                    y,
                    sign,
                    Style::default().fg(sc).bg(bg),
                    sx + SIGN_W,
                );
                let (text, spans) = app.line_with_spans(path, op, kind == OpKind::Del);
                draw_code(
                    buf,
                    code_x,
                    y,
                    code_w,
                    &text,
                    &spans,
                    app.scroll_x,
                    bg,
                    &t,
                    tab,
                );
                if let Some(n) = op.new_no.filter(|_| kind != OpKind::Del) {
                    app.draw_line_overlays(buf, code_x, y, code_w, n, &text, bg);
                }
            }
            DRow::Split(None, _) => {}
            DRow::EmptyLine => {
                if nw > 0 {
                    let num = Style::default().fg(t.lineno).bg(t.bg);
                    put(
                        buf,
                        body.x + ow,
                        y,
                        &format!("{:>5}", 1),
                        num,
                        body.x + ow + nw,
                    );
                }
            }
        }
    }
}

fn render_split(app: &mut App, buf: &mut Buffer, body: Rect, path: &str) {
    let t = app.theme.clone();
    let half = body.width.saturating_sub(1) / 2;
    let lx = body.x;
    let dx = body.x + half;
    let rx = dx + 1;
    let rw = body.right().saturating_sub(rx);
    let nw = if app.cfg.line_numbers { NUM_W } else { 0 };
    let tab = app.cfg.tab_width;
    app.geom = Some(CodeGeom {
        body_y: body.y,
        body_h: body.height,
        code_x: rx + nw + 1 + SIGN_W,
        code_w: body.right().saturating_sub(rx + nw + 1 + SIGN_W),
        side_x: rx,
    });
    let rows: Vec<DRow> = app
        .view
        .rows
        .iter()
        .skip(app.scroll_y)
        .take(body.height as usize)
        .copied()
        .collect();
    for (i, row) in rows.into_iter().enumerate() {
        let y = body.y + i as u16;
        match row {
            DRow::Header(h) => {
                set_bg(buf, Rect::new(body.x, y, body.width, 1), t.accent_900);
                let text = app.hunk_header(h);
                put(
                    buf,
                    body.x + 1,
                    y,
                    &text,
                    Style::default().fg(t.accent_300).bg(t.accent_900),
                    body.right(),
                );
                continue;
            }
            DRow::Blank => {}
            DRow::Split(l, r) => {
                for (side, oi) in [(0, l), (1, r)] {
                    let (x, w) = if side == 0 { (lx, half) } else { (rx, rw) };
                    let area = Rect::new(x, y, w, 1);
                    let Some(oi) = oi else {
                        set_bg(buf, area, t.empty_bg);
                        continue;
                    };
                    let Some(op) = app.op(oi) else { continue };
                    let kind = op.kind;
                    let bg = if side == 1 {
                        app.line_bg(op, row_bg(&t, kind, true))
                    } else {
                        row_bg(&t, kind, true)
                    };
                    set_bg(buf, area, bg);
                    let no = if side == 0 { op.old_no } else { op.new_no };
                    if nw > 0
                        && let Some(n) = no
                    {
                        put(
                            buf,
                            x,
                            y,
                            &format!("{n:>5}"),
                            Style::default().fg(t.lineno).bg(bg),
                            x + nw,
                        );
                        if side == 1 {
                            app.draw_diag_marker(buf, x, y, n, bg);
                        }
                    }
                    let sx = x + nw + 1;
                    let (sign, sc) = match kind {
                        OpKind::Add => (" + ", t.add),
                        OpKind::Del => (" − ", t.del),
                        OpKind::Context => ("   ", t.dim),
                    };
                    put(
                        buf,
                        sx,
                        y,
                        sign,
                        Style::default().fg(sc).bg(bg),
                        sx + SIGN_W,
                    );
                    let cx = sx + SIGN_W;
                    let cw = (x + w).saturating_sub(cx);
                    let (text, spans) = app.line_with_spans(path, op, side == 0);
                    draw_code(buf, cx, y, cw, &text, &spans, app.scroll_x, bg, &t, tab);
                    if side == 1
                        && let Some(n) = op.new_no
                    {
                        app.draw_line_overlays(buf, cx, y, cw, n, &text, bg);
                    }
                }
            }
            DRow::Line(_) | DRow::EmptyLine => {}
        }
        put(buf, dx, y, "│", Style::default().fg(t.border), dx + 1);
    }
    let used = app
        .view
        .rows
        .len()
        .saturating_sub(app.scroll_y)
        .min(body.height as usize);
    for y in body.y + used as u16..body.bottom() {
        put(buf, dx, y, "│", Style::default().fg(t.border), dx + 1);
    }
}

fn head_line(text: &str, starts: &[usize], i: usize) -> String {
    let Some(&s) = starts.get(i) else {
        return String::new();
    };
    let e = starts.get(i + 1).copied().unwrap_or(text.len());
    text[s..e].to_string()
}

impl App {
    /// Line text (no newline) and highlight spans for one side of an op.
    pub fn line_with_spans(&mut self, path: &str, op: DiffOp, old: bool) -> (String, Vec<Span>) {
        if old {
            let Some(no) = op.old_no else {
                return (String::new(), Vec::new());
            };
            let Some(Some(h)) = self.heads.get_mut(path) else {
                return (String::new(), Vec::new());
            };
            let crate::app::HeadData { text, starts, hl } = h;
            let i = no as usize - 1;
            let spans = hl.spans(i, |k| head_line(text, starts, k));
            let line = head_line(text, starts, i);
            (line.trim_end_matches(['\n', '\r']).to_string(), spans)
        } else {
            let Some(no) = op.new_no else {
                return (String::new(), Vec::new());
            };
            let Some(b) = self.buffers.get_mut(path) else {
                return (String::new(), Vec::new());
            };
            let i = no as usize - 1;
            let crate::editor::buffer::Buffer { rope, hl, .. } = b;
            let get = |k: usize| {
                if k < rope.len_lines() {
                    rope.line(k).to_string()
                } else {
                    String::new()
                }
            };
            let spans = hl.spans(i, get);
            let mut line = get(i);
            while line.ends_with(['\n', '\r']) {
                line.pop();
            }
            (line, spans)
        }
    }

    pub fn hunk_header(&self, h: usize) -> String {
        match &self.view.content {
            Content::File { diff, .. } => diff.hunks.get(h).map(|h| h.header()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn file_changed(&self, path: &str) -> bool {
        self.info(path).is_some_and(|i| i.status.changed())
    }

    pub fn dir_totals(&self, dir: usize) -> (u32, u32) {
        self.tree
            .files_under(dir)
            .into_iter()
            .filter_map(|id| self.files.get(&self.tree.nodes[id].path))
            .filter(|i| i.status.changed())
            .fold((0, 0), |(a, d), i| (a + i.add, d + i.del))
    }
}
