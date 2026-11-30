//! Popups: help, dialogs, completion, hover. All use the `surface`
//! background and a rounded `popup_border` frame with 1 column of padding,
//! drawn over everything else.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use super::{bold, fg, fill, put, put_trunc};
use crate::app::App;
use crate::theme::Theme;

/// Every key binding, grouped. The help overlay replaces the hint bar.
pub const HELP: &[(&str, &[(&str, &str)])] = &[
    (
        "Global",
        &[
            ("Tab", "toggle focus Files ↔ diff"),
            ("Alt+← / Alt+→", "focus Files / diff"),
            ("t", "show or hide Files"),
            ("f", "filter: all ↔ changed only"),
            ("s", "unified ↔ split"),
            ("w", "pause or resume file watching"),
            ("n / N", "next / previous changed file"),
            ("Ctrl+J", "terminal: open / focus / hide"),
            ("Ctrl+T", "color theme (live preview)"),
            ("Ctrl+K", "file icons: none / symbols / emoji"),
            ("?", "this help"),
            ("q, Ctrl+C", "quit"),
            ("Ctrl+Z", "suspend"),
        ],
    ),
    (
        "Files",
        &[
            ("↑ ↓ / k j", "move"),
            ("Home / End", "first / last"),
            ("→ Enter Space", "open directory or file"),
            ("←", "collapse, or go to parent"),
            ("right-click", "menu: new file/folder, rename, delete"),
            ("Ctrl+N", "new file (in the selected folder)"),
            ("Ctrl+Shift+N", "new folder"),
            ("F2", "rename the selected file or folder"),
        ],
    ),
    (
        "Diff",
        &[
            ("↑ ↓ / k j", "scroll a line"),
            ("PgUp PgDn Space", "scroll 80%"),
            ("Home / End", "top / bottom"),
            ("← → / Shift+wheel", "scroll sideways"),
            ("scrollbar", "click to page, drag to scroll"),
            ("] / [  ▼ / ▲", "next / previous change"),
            ("e, Enter, click", "edit"),
        ],
    ),
    (
        "Edit",
        &[
            ("Esc", "close popup, or leave edit mode"),
            ("Ctrl+S", "save"),
            ("Ctrl+Z / Ctrl+Y", "undo / redo (also Ctrl+Shift+Z)"),
            ("Ctrl+C X V", "copy / cut / paste"),
            ("Ctrl+A", "select all"),
            (
                "Shift+move, drag",
                "select (double/triple click: word/line)",
            ),
            ("Ctrl+← / Ctrl+→", "word left / right"),
            ("Ctrl+Backspace", "delete word"),
            ("Tab / Shift+Tab", "indent / dedent"),
            ("Ctrl+Space", "completion"),
            ("Ctrl+K", "hover"),
            (
                "F12, Ctrl+click",
                "go to definition (Ctrl+hover underlines)",
            ),
            ("Ctrl+O", "jump back"),
        ],
    ),
    (
        "Dialogs",
        &[
            ("s / d / c", "quit: save all / discard / cancel"),
            ("r / k", "file changed on disk: reload / keep mine"),
        ],
    ),
];

/// Draw a rounded frame filled with `surface`; returns the inner rect
/// (inside the border and the 1-column padding).
pub fn frame(buf: &mut Buffer, r: Rect, t: &Theme) -> Rect {
    let r = r.intersection(buf.area);
    if r.width < 2 || r.height < 2 {
        return Rect::default();
    }
    fill(buf, r, Style::default().bg(t.surface).fg(t.text));
    let b = Style::default().fg(t.popup_border).bg(t.surface);
    let (l, rt, top, bot) = (r.x, r.right() - 1, r.y, r.bottom() - 1);
    put(buf, l, top, "╭", b, l + 1);
    put(buf, rt, top, "╮", b, rt + 1);
    put(buf, l, bot, "╰", b, l + 1);
    put(buf, rt, bot, "╯", b, rt + 1);
    for x in l + 1..rt {
        put(buf, x, top, "─", b, x + 1);
        put(buf, x, bot, "─", b, x + 1);
    }
    for y in top + 1..bot {
        put(buf, l, y, "│", b, l + 1);
        put(buf, rt, y, "│", b, rt + 1);
    }
    Rect::new(
        r.x + 2,
        r.y + 1,
        r.width.saturating_sub(4),
        r.height.saturating_sub(2),
    )
}

fn help_lines() -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for (i, (group, keys)) in HELP.iter().enumerate() {
        if i > 0 {
            out.push((String::new(), String::new(), false));
        }
        out.push((group.to_string(), String::new(), true));
        for (k, d) in keys.iter() {
            out.push((k.to_string(), d.to_string(), false));
        }
    }
    out
}

pub fn render_help(app: &mut App, buf: &mut Buffer, area: Rect) {
    let t = app.theme.clone();
    let lines = help_lines();
    let key_w = lines.iter().map(|l| l.0.width()).max().unwrap_or(0) as u16;
    let desc_w = lines.iter().map(|l| l.1.width()).max().unwrap_or(0) as u16;
    let w = (key_w + desc_w + 3 + 4).min(area.width.saturating_sub(2));
    // Stay inside the panes: keep the separator and bottom bar visible.
    let h = (lines.len() as u16 + 2 + 2).min(area.height.saturating_sub(4));
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(2).saturating_sub(h) / 2;
    let inner = frame(buf, Rect::new(x, y, w, h), &t);
    if inner.height == 0 {
        return;
    }
    let bg = t.surface;
    put(
        buf,
        inner.x,
        inner.y,
        "Key bindings",
        bold(t.accent).bg(bg),
        inner.right(),
    );
    let body = inner.height.saturating_sub(1) as usize;
    let max_scroll = lines.len().saturating_sub(body);
    let scroll = app.help.unwrap_or(0).min(max_scroll);
    app.help = Some(scroll);
    if scroll < max_scroll {
        let more = "↓ more";
        let mx = inner.right().saturating_sub(more.width() as u16);
        put(buf, mx, inner.y, more, fg(t.dim).bg(bg), inner.right());
    }
    for (i, (k, d, heading)) in lines.iter().skip(scroll).take(body).enumerate() {
        let ly = inner.y + 1 + i as u16;
        if *heading {
            put(
                buf,
                inner.x,
                ly,
                k,
                bold(t.accent_300).bg(bg),
                inner.right(),
            );
        } else {
            put(buf, inner.x, ly, k, fg(t.text).bg(bg), inner.right());
            put_trunc(
                buf,
                inner.x + key_w + 3,
                ly,
                d,
                fg(t.dim).bg(bg),
                inner.right().saturating_sub(inner.x + key_w + 3),
            );
        }
    }
}

/// The quit dialog: `Unsaved changes in N files. [s]ave all  [d]iscard  [c]ancel`.
pub fn render_dialog(app: &mut App, buf: &mut Buffer, area: Rect) {
    let t = app.theme.clone();
    let (msg, keys): (String, Vec<(&str, &str)>) = match app.dialog.clone() {
        Some(crate::edit::Dialog::Quit(n)) => (
            format!(
                "Unsaved changes in {n} file{}.",
                if n == 1 { "" } else { "s" }
            ),
            vec![("[s]", "ave all"), ("[d]", "iscard"), ("[c]", "ancel")],
        ),
        Some(crate::edit::Dialog::Delete {
            path,
            is_dir,
            files,
        }) => (
            if is_dir {
                format!(
                    "Delete {path}/ and the {files} file{} in it?",
                    if files == 1 { "" } else { "s" }
                )
            } else {
                format!("Delete {path}?")
            },
            vec![("[y]", "es"), ("[n]", "o")],
        ),
        None => return,
    };
    let keys_w: usize = keys
        .iter()
        .map(|(a, b)| a.width() + b.width())
        .sum::<usize>()
        + 4;
    let w = (msg.width().max(keys_w) as u16 + 4).min(area.width);
    let h = 4u16.min(area.height);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    let inner = frame(buf, Rect::new(x, y, w, h), &t);
    if inner.height < 2 {
        return;
    }
    let bg = t.surface;
    put(
        buf,
        inner.x,
        inner.y,
        &msg,
        fg(t.text).bg(bg),
        inner.right(),
    );
    let mut kx = inner.x;
    for (i, (k, rest)) in keys.iter().enumerate() {
        if i > 0 {
            kx += 2;
        }
        kx = put(
            buf,
            kx,
            inner.y + 1,
            k,
            bold(t.accent).bg(bg),
            inner.right(),
        );
        kx = put(buf, kx, inner.y + 1, rest, fg(t.text).bg(bg), inner.right());
    }
}

pub fn render(app: &mut App, buf: &mut Buffer, area: Rect) {
    app.render_popups(buf, area);
    if app.help.is_some() {
        render_help(app, buf, area);
    }
    render_dialog(app, buf, area);
}

/// Word-wrap text to `width` columns (hard-breaking long words).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split(' ') {
            let mut word = word.to_string();
            loop {
                let lw = line.width();
                let ww = word.width();
                let sep = usize::from(!line.is_empty());
                if lw + sep + ww <= width {
                    if sep == 1 {
                        line.push(' ');
                    }
                    line.push_str(&word);
                    break;
                }
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                    continue;
                }
                // a word longer than the width: hard break
                let mut cut = String::new();
                let mut rest = String::new();
                for c in word.chars() {
                    if cut.width() < width {
                        cut.push(c);
                    } else {
                        rest.push(c);
                    }
                }
                out.push(cut);
                word = rest;
                if word.is_empty() {
                    break;
                }
            }
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps() {
        assert_eq!(wrap("aaa bbb ccc", 7), vec!["aaa bbb", "ccc"]);
        assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap("a\n\nb", 5), vec!["a", "", "b"]);
    }
}
