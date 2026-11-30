//! Ctrl+K (outside edit mode): the icon-set picker. Moving through the list
//! previews each set live; Enter keeps it (saved in state.toml), Esc
//! reverts.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::icons::{IconSet, SETS};

#[derive(Debug, Clone)]
pub struct IconPicker {
    pub selected: usize,
    /// The set in use when the picker opened (Esc goes back to it).
    pub original: IconSet,
    /// Screen rect of the rows (for clicks).
    pub rows: Option<Rect>,
}

impl App {
    pub fn open_icon_picker(&mut self) {
        let selected = SETS
            .iter()
            .position(|(s, _, _)| *s == self.icon_set)
            .unwrap_or(0);
        self.icon_picker = Some(IconPicker {
            selected,
            original: self.icon_set,
            rows: None,
        });
        self.needs_render = true;
    }

    fn icon_move(&mut self, delta: isize) {
        let Some(p) = self.icon_picker.as_mut() else {
            return;
        };
        let n = SETS.len() as isize;
        p.selected = (p.selected as isize + delta).rem_euclid(n) as usize;
        self.icon_set = SETS[p.selected].0;
        self.needs_render = true;
    }

    fn icon_keep(&mut self) {
        let Some(p) = self.icon_picker.take() else {
            return;
        };
        let set = SETS[p.selected].0;
        self.icon_set = set;
        self.state.icons = Some(set.id().to_string());
        self.save_state();
        self.show_toast(&format!("icons: {}", set.name()));
    }

    fn icon_cancel(&mut self) {
        if let Some(p) = self.icon_picker.take() {
            self.icon_set = p.original;
            self.needs_render = true;
        }
    }

    /// Keys while the picker is open. Always consumes the key.
    pub fn on_icon_picker_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Up | KeyCode::Char('k') if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                self.icon_move(-1)
            }
            KeyCode::Down | KeyCode::Char('j') => self.icon_move(1),
            KeyCode::Enter | KeyCode::Char(' ') => self.icon_keep(),
            KeyCode::Esc | KeyCode::Char('q') => self.icon_cancel(),
            KeyCode::Char('k') if k.modifiers.contains(KeyModifiers::CONTROL) => self.icon_cancel(),
            _ => {}
        }
        self.needs_render = true;
    }

    /// A click while the picker is open: choose the clicked set, or close
    /// the picker (reverting) when clicking elsewhere.
    pub fn icon_picker_click(&mut self, x: u16, y: u16) -> bool {
        let Some(p) = self.icon_picker.clone() else {
            return false;
        };
        if let Some(r) = p.rows
            && x >= r.x
            && x < r.right()
            && y >= r.y
            && y < r.bottom()
        {
            let i = (y - r.y) as usize;
            if i < SETS.len() {
                self.icon_picker.as_mut().unwrap().selected = i;
                self.icon_keep();
            }
            return true;
        }
        self.icon_cancel();
        true
    }

    pub fn icon_picker_wheel(&mut self, up: bool) -> bool {
        if self.icon_picker.is_none() {
            return false;
        }
        self.icon_move(if up { -1 } else { 1 });
        true
    }

    pub fn render_icon_picker(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(p) = self.icon_picker.clone() else {
            return;
        };
        let t = self.theme.clone();
        let footer = "↑↓ preview · Enter keep · Esc cancel";
        let name_w = SETS.iter().map(|(_, _, n)| n.width()).max().unwrap_or(0) as u16;
        let sample_w = SETS
            .iter()
            .map(|(s, _, _)| s.sample().width())
            .max()
            .unwrap_or(0) as u16;
        let w = ((2 + name_w + 3 + sample_w).max(footer.width() as u16) + 4).min(area.width);
        let h = SETS.len() as u16 + 4;
        let x = area.x + area.width.saturating_sub(w) / 2;
        let y = area.y + area.height.saturating_sub(2).saturating_sub(h) / 3;
        let inner = crate::ui::popup::frame(buf, Rect::new(x, y, w, h), &t);
        if inner.height < 2 {
            return;
        }
        crate::ui::put(
            buf,
            inner.x,
            inner.y,
            "File icons",
            Style::default()
                .fg(t.accent)
                .bg(t.surface)
                .add_modifier(Modifier::BOLD),
            inner.right(),
        );
        let rows_y = inner.y + 1;
        for (i, (set, _, name)) in SETS.iter().enumerate() {
            let ry = rows_y + i as u16;
            let selected = i == p.selected;
            let bg = if selected { t.accent_900 } else { t.surface };
            crate::ui::set_bg(buf, Rect::new(x + 1, ry, w.saturating_sub(2), 1), bg);
            let mark = if *set == p.original { "✓ " } else { "  " };
            let nx = crate::ui::put(
                buf,
                inner.x,
                ry,
                mark,
                Style::default().fg(t.add).bg(bg),
                inner.right(),
            );
            let st = if selected {
                Style::default()
                    .fg(t.text)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.text).bg(bg)
            };
            crate::ui::put(buf, nx, ry, name, st, inner.right());
            let sample = set.sample();
            let sx = inner.right().saturating_sub(sample.width() as u16);
            crate::ui::put(
                buf,
                sx,
                ry,
                sample,
                Style::default().fg(t.accent_300).bg(bg),
                inner.right(),
            );
        }
        let fy = rows_y + SETS.len() as u16;
        crate::ui::put(
            buf,
            inner.x,
            fy.min(inner.bottom()),
            footer,
            Style::default().fg(t.dim).bg(t.surface),
            inner.right(),
        );
        if let Some(pm) = self.icon_picker.as_mut() {
            pm.rows = Some(Rect::new(x, rows_y, w, SETS.len() as u16));
        }
    }
}
