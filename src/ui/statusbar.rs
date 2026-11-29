//! Bottom bar (spec §6.2). Deliberately no key hints, mode badge, path,
//! watcher label or last-changed file.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use super::{fg, put};
use crate::app::{App, Hit};

pub fn render(app: &mut App, buf: &mut Buffer, r: Rect) {
    let t = app.theme.clone();
    let l = app.layout();
    let y = r.y;
    let mut x = r.x + 1;
    // Files toggle.
    let (icon, ic) = if app.tree_shown() {
        ("◧", t.accent)
    } else {
        ("▤", t.text)
    };
    let nx = put(buf, x, y, icon, fg(ic), r.right());
    app.hits
        .push((Rect::new(x, y, (nx - x).max(1), 1), Hit::FilesButton));
    x = nx;
    if !l.narrow {
        x = put(
            buf,
            x + 2,
            y,
            &format!("⎇ {}", app.branch),
            fg(t.accent_300),
            r.right(),
        );
    }
    let (i, n) = app.changed_counter();
    let counter = match i {
        Some(i) => format!("{i}/{n} changed"),
        None => format!("{n} changed"),
    };
    x = put(buf, x + 2, y, &counter, fg(t.text), r.right());
    let (a, d) = app.totals();
    x = put(buf, x + 2, y, &format!("+{a}"), fg(t.add), r.right());
    x = put(buf, x + 1, y, &format!("−{d}"), fg(t.del), r.right());

    // Right group: diagnostics, then ▲ ▼.
    let mut right: Vec<(String, Style, Option<Hit>)> = Vec::new();
    let (errs, warns) = app.diag_counts();
    if errs > 0 {
        right.push((format!("✖ {errs}"), fg(t.del), None));
        right.push(("  ".into(), Style::default(), None));
    }
    if warns > 0 {
        right.push((format!("⚠ {warns}"), fg(t.modc), None));
        right.push(("  ".into(), Style::default(), None));
    }
    right.push(("▲".into(), fg(t.text), Some(Hit::PrevChange)));
    right.push(("  ".into(), Style::default(), None));
    right.push(("▼".into(), fg(t.text), Some(Hit::NextChange)));
    let rw: u16 = right.iter().map(|(s, _, _)| s.width() as u16).sum();
    let rx = r.right().saturating_sub(1 + rw);
    let mut cx = rx;
    for (s, st, hit) in right {
        let nx = put(buf, cx, y, &s, st, r.right());
        if let Some(h) = hit {
            // A little wider than the glyph so it's easy to hit.
            let hx = cx.saturating_sub(1);
            app.hits.push((Rect::new(hx, y, 3, 1), h));
        }
        cx = nx;
    }
    // Toast, just left of the right group.
    if let Some((msg, _)) = app.toast.clone() {
        let w = msg.width() as u16;
        let tx = rx.saturating_sub(2 + w).max(x + 2);
        if tx < rx {
            put(buf, tx, y, &msg, fg(t.dim), rx.saturating_sub(1));
        }
    }
}
