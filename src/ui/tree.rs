//! File tree pane (spec §6.4).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use super::{bold, fg, put, put_trunc, set_bg};
use crate::app::{App, Focus, Hit};
use crate::config::Filter;
use crate::git::status::Status;

pub fn render(app: &mut App, buf: &mut Buffer, r: Rect) {
    let t = app.theme.clone();
    let focused = app.focus == Focus::Tree;
    // Title row.
    let title_c = if focused { t.accent } else { t.dim };
    let x = put(buf, r.x + 1, r.y, "Files", bold(title_c), r.right());
    let label = match app.filter {
        Filter::All => "all [f]",
        Filter::Changed => "changed only [f]",
    };
    let lx = x + 2;
    let end = put(buf, lx, r.y, label, fg(t.dim), r.right());
    app.hits.push((
        Rect::new(lx, r.y, end.saturating_sub(lx), 1),
        Hit::FilterToggle,
    ));

    let rows = r.height.saturating_sub(1) as usize;
    let now = std::time::Instant::now();
    for (i, &id) in app
        .visible
        .iter()
        .skip(app.tree_scroll)
        .take(rows)
        .enumerate()
    {
        let y = r.y + 1 + i as u16;
        let node = &app.tree.nodes[id];
        let row = Rect::new(r.x, y, r.width, 1);
        let selected = app.selected == Some(id);
        let flashing = app
            .flashes
            .get(&node.path)
            .is_some_and(|t0| now.duration_since(*t0) < crate::app::FLASH);
        if flashing {
            set_bg(buf, row, t.accent_800);
        } else if selected {
            set_bg(buf, row, if focused { t.accent_900 } else { t.sel_dim });
        }
        let mut x = r.x + 1;
        for _ in 0..node.depth {
            let g = if app.cfg.tree_guides { "│ " } else { "  " };
            x = put(buf, x, y, g, fg(t.border), r.right());
        }
        // Arrow (folders only), then the icon and a space (unless icons are off).
        if node.is_dir {
            let arrow = if node.expanded { "▾ " } else { "▸ " };
            x = put(buf, x, y, arrow, fg(t.dim), r.right());
        } else {
            x = put(buf, x, y, "  ", Style::default(), r.right());
        }
        if let Some((icon, st)) =
            app.icon_set
                .icon(&node.name, node.is_dir, node.expanded, &t, app.truecolor)
        {
            x = put(buf, x, y, icon, st, r.right());
            x = put(buf, x, y, " ", Style::default(), r.right());
        }
        // Right column.
        let info = app.files.get(&node.path);
        let status = info.map(|i| i.status).unwrap_or(Status::Clean);
        let has_errors = app.has_errors(&node.path);
        let mut right: Vec<(String, Style)> = Vec::new();
        if node.is_dir {
            if node.changes > 0 {
                right.push((format!("•{}", node.changes), fg(t.dim)));
            }
        } else {
            let sc = status_color(&t, status);
            let letter_c = if has_errors { t.del } else { sc };
            if status.changed() {
                right.push((status.letter().to_string(), fg(letter_c)));
            } else if has_errors {
                right.push(("●".to_string(), fg(t.del)));
            }
            if app.is_dirty(&node.path) {
                right.push(("●".to_string(), fg(t.modc)));
            }
        }
        let rw: u16 = right.iter().map(|(s, _)| s.width() as u16).sum();
        let rx = r.right().saturating_sub(1 + rw);
        let mut cx = rx;
        for (s, st) in &right {
            cx = put(buf, cx, y, s, *st, r.right());
        }
        // Name.
        let avail = rx.saturating_sub(x + 1);
        if node.is_dir {
            put_trunc(
                buf,
                x,
                y,
                &format!("{}/", node.name),
                fg(t.accent_300),
                avail,
            );
        } else {
            let c = status_color(&t, status);
            put_trunc(buf, x, y, &node.name, fg(c), avail);
        }
        app.hits.push((row, Hit::TreeRow(id)));
    }
}

pub fn status_color(t: &crate::theme::Theme, s: Status) -> ratatui::style::Color {
    match s {
        Status::Added => t.add,
        Status::Modified => t.modc,
        Status::Deleted => t.del,
        Status::Clean => t.text,
    }
}
