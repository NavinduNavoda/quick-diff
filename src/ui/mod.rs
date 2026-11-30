//! Rendering. Everything is drawn cell by cell into the frame buffer, only
//! for visible rows.

pub mod diff_view;
pub mod layout;
pub mod popup;
pub mod statusbar;
pub mod tree;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Hit};

/// Make a grapheme safe to send to the terminal: control characters become
/// visible symbols (`␛` for ESC, `␍` for CR, `␡` for DEL, `�` for C1
/// controls), so file contents and names can never inject escape sequences.
pub fn safe_grapheme(g: &str) -> Cow<'_, str> {
    if !g.chars().any(char::is_control) {
        return Cow::Borrowed(g);
    }
    Cow::Owned(
        g.chars()
            .map(|c| match c as u32 {
                n @ 0..=0x1f => char::from_u32(0x2400 + n).unwrap_or('\u{fffd}'),
                0x7f => '\u{2421}',
                _ if c.is_control() => '\u{fffd}',
                _ => c,
            })
            .collect(),
    )
}

/// Display width of a grapheme as `put` draws it (control characters show
/// as one-column symbols).
pub fn grapheme_cols(g: &str) -> usize {
    safe_grapheme(g).width()
}

/// Draw `s` at (x, y), stopping before `max_x`. Returns the next x.
pub fn put(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max_x: u16) -> u16 {
    let mut cx = x;
    let area = buf.area;
    if y >= area.bottom() {
        return x;
    }
    for g in s.graphemes(true) {
        let g = safe_grapheme(g);
        let g = g.as_ref();
        let w = g.width() as u16;
        if w == 0 {
            continue;
        }
        if cx + w > max_x || cx + w > area.right() {
            break;
        }
        if let Some(c) = buf.cell_mut((cx, y)) {
            c.set_symbol(g);
            c.set_style(style);
        }
        for k in 1..w {
            if let Some(c) = buf.cell_mut((cx + k, y)) {
                c.set_symbol("");
                c.set_style(style);
            }
        }
        cx += w;
    }
    cx
}

/// Draw `s` truncated to `width` columns, ending with `…` if it was cut.
pub fn put_trunc(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, width: u16) -> u16 {
    if width == 0 {
        return x;
    }
    if s.width() as u16 <= width {
        return put(buf, x, y, s, style, x + width);
    }
    let mut out = String::new();
    let mut w = 0u16;
    for g in s.graphemes(true) {
        let gw = grapheme_cols(g) as u16;
        if w + gw + 1 > width {
            break;
        }
        out.push_str(g);
        w += gw;
    }
    out.push('…');
    put(buf, x, y, &out, style, x + width)
}

pub fn fill(buf: &mut Buffer, r: Rect, style: Style) {
    let r = r.intersection(buf.area);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.reset();
                c.set_symbol(" ");
                c.set_style(style);
            }
        }
    }
}

/// Set the background of a region without touching its text.
pub fn set_bg(buf: &mut Buffer, r: Rect, bg: Color) {
    let r = r.intersection(buf.area);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_bg(bg);
            }
        }
    }
}

pub fn fg(c: Color) -> Style {
    Style::default().fg(c)
}

pub fn bold(c: Color) -> Style {
    Style::default().fg(c).add_modifier(Modifier::BOLD)
}

/// Render the whole app.
pub fn render(app: &mut App, f: &mut Frame) {
    app.size = (f.area().width, f.area().height);
    app.ensure_view();
    app.reveal_cursor_now();
    app.hits.clear();
    let theme = app.theme.clone();
    let l = app.layout();
    let area = f.area();
    let buf = f.buffer_mut();
    fill(buf, area, Style::default().bg(theme.bg).fg(theme.text));
    if l.height < 3 || l.width < 10 {
        return;
    }

    app.geom = None;
    app.scrollbar = None;
    // Area hits go first so the finer regions drawn inside them win.
    app.hits.push((l.diff, Hit::DiffArea));
    diff_view::render(app, buf, l.diff);
    if let Some(tr) = l.tree {
        if l.overlay {
            fill(buf, tr, Style::default().bg(theme.bg).fg(theme.text));
        }
        app.hits.push((tr, Hit::TreeArea));
        tree::render(app, buf, tr);
    }
    if let Some(dx) = l.divider {
        for y in 0..l.pane_height() {
            put(buf, dx, y, "│", fg(theme.border), dx + 1);
        }
        app.hits
            .push((Rect::new(dx, 0, 1, l.pane_height()), Hit::Divider));
    }
    // Separator above the bottom bar, joined to the divider.
    for x in 0..l.width {
        put(buf, x, l.sep_y, "─", fg(theme.border), x + 1);
    }
    // The terminal panel sits between the panes and the separator; the
    // tree divider joins its header instead of the separator.
    let term_cursor = match l.term {
        Some(tr) => app.render_terminal(buf, tr, l.divider),
        None => {
            if let Some(dx) = l.divider {
                put(buf, dx, l.sep_y, "┴", fg(theme.border), dx + 1);
            }
            None
        }
    };
    statusbar::render(app, buf, Rect::new(0, l.bar_y, l.width, 1));
    popup::render(app, buf, area);
    app.render_menu(buf, area);
    app.render_theme_picker(buf, area);
    app.render_icon_picker(buf, area);
    let prompt_cursor = app.render_prompt(buf, area);
    // The terminal cursor: the name prompt's, the shell's, or the editor's.
    if let Some((x, y)) = prompt_cursor {
        f.set_cursor_position((x, y));
    } else if app.help.is_none()
        && app.dialog.is_none()
        && let Some((x, y)) = term_cursor.or_else(|| app.cursor_screen())
    {
        f.set_cursor_position((x, y));
    }
}

/// Hit test: the topmost region containing (x, y).
pub fn hit_at(app: &App, x: u16, y: u16) -> Option<Hit> {
    app.hits
        .iter()
        .rev()
        .find(|(r, _)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        .map(|(_, h)| h.clone())
}
