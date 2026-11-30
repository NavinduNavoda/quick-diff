//! Ctrl+T: the color theme picker. Moving through the list previews each
//! theme live; Enter keeps it (saved in state.toml), Esc reverts.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::theme::{PALETTES, Theme, palette};

#[derive(Debug, Clone)]
pub struct ThemePicker {
    pub selected: usize,
    /// The theme in use when the picker opened (Esc goes back to it).
    pub original: String,
    /// Screen rect of the rows (for clicks).
    pub rows: Option<Rect>,
}

impl App {
    /// Switch the theme now (no persistence).
    pub fn apply_theme(&mut self, id: &str) {
        let id = palette(id).map(|p| p.id).unwrap_or(PALETTES[0].id);
        self.theme = Theme::named(id, &self.cfg.theme, self.truecolor);
        self.theme_id = id.to_string();
        self.needs_render = true;
    }

    pub fn open_theme_picker(&mut self) {
        let selected = PALETTES
            .iter()
            .position(|p| p.id == self.theme_id)
            .unwrap_or(0);
        self.theme_picker = Some(ThemePicker {
            selected,
            original: self.theme_id.clone(),
            rows: None,
        });
        self.needs_render = true;
    }

    fn picker_move(&mut self, delta: isize) {
        let Some(p) = self.theme_picker.as_mut() else {
            return;
        };
        let n = PALETTES.len() as isize;
        p.selected = (p.selected as isize + delta).rem_euclid(n) as usize;
        let id = PALETTES[p.selected].id;
        self.apply_theme(id);
    }

    /// Keep the selected theme and remember it.
    fn picker_keep(&mut self) {
        let Some(p) = self.theme_picker.take() else {
            return;
        };
        let pal = &PALETTES[p.selected];
        self.apply_theme(pal.id);
        self.state.theme = Some(pal.id.to_string());
        self.save_state();
        self.show_toast(&format!("theme: {}", pal.name));
    }

    fn picker_cancel(&mut self) {
        if let Some(p) = self.theme_picker.take() {
            self.apply_theme(&p.original);
        }
    }

    /// Keys while the picker is open. Always consumes the key.
    pub fn on_theme_picker_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.picker_move(-1),
            KeyCode::Down | KeyCode::Char('j') => self.picker_move(1),
            KeyCode::Enter | KeyCode::Char(' ') => self.picker_keep(),
            KeyCode::Esc | KeyCode::Char('q') => self.picker_cancel(),
            KeyCode::Char('t')
                if k.modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL) =>
            {
                self.picker_cancel()
            }
            _ => {}
        }
        self.needs_render = true;
    }

    /// A click while the picker is open: choose the clicked theme, or close
    /// the picker (reverting) when clicking elsewhere.
    pub fn theme_picker_click(&mut self, x: u16, y: u16) -> bool {
        let Some(p) = self.theme_picker.clone() else {
            return false;
        };
        if let Some(r) = p.rows
            && x >= r.x
            && x < r.right()
            && y >= r.y
            && y < r.bottom()
        {
            let i = (y - r.y) as usize;
            if i < PALETTES.len() {
                self.theme_picker.as_mut().unwrap().selected = i;
                self.picker_keep();
            }
            return true;
        }
        self.picker_cancel();
        true
    }

    pub fn theme_picker_wheel(&mut self, up: bool) -> bool {
        if self.theme_picker.is_none() {
            return false;
        }
        self.picker_move(if up { -1 } else { 1 });
        true
    }

    pub fn render_theme_picker(&mut self, buf: &mut TBuf, area: Rect) {
        let Some(p) = self.theme_picker.clone() else {
            return;
        };
        let t = self.theme.clone();
        let name_w = PALETTES.iter().map(|p| p.name.width()).max().unwrap_or(0) as u16;
        let footer = "↑↓ preview · Enter keep · Esc cancel";
        let swatch_w = 10u16;
        let w = (2 + name_w + 3 + swatch_w).max(footer.width() as u16) + 4;
        let w = w.min(area.width);
        let h = PALETTES.len() as u16 + 4;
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
            "Color theme",
            Style::default()
                .fg(t.accent)
                .bg(t.surface)
                .add_modifier(Modifier::BOLD),
            inner.right(),
        );
        let rows_y = inner.y + 1;
        for (i, pal) in PALETTES.iter().enumerate() {
            let ry = rows_y + i as u16;
            if ry >= inner.bottom() {
                break;
            }
            let selected = i == p.selected;
            let bg = if selected { t.accent_900 } else { t.surface };
            crate::ui::set_bg(buf, Rect::new(x + 1, ry, w.saturating_sub(2), 1), bg);
            let mark = if pal.id == p.original { "✓ " } else { "  " };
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
            crate::ui::put(buf, nx, ry, pal.name, st, inner.right());
            // A swatch in the theme's own colors: background, then accents.
            let th = Theme::named(pal.id, &self.cfg.theme, self.truecolor);
            let sx = inner.right().saturating_sub(swatch_w);
            let colors = [
                th.bg,
                th.accent,
                th.accent_400,
                th.add,
                th.del,
                th.modc,
                th.str_,
                th.accent_300,
            ];
            crate::ui::put(buf, sx, ry, "  ", Style::default().bg(th.bg), sx + 2);
            for (k, c) in colors.iter().skip(1).enumerate() {
                let cx = sx + 2 + k as u16;
                crate::ui::put(buf, cx, ry, "■", Style::default().fg(*c).bg(th.bg), cx + 1);
            }
            let end = sx + 2 + colors.len() as u16 - 1;
            if end < inner.right() {
                crate::ui::put(buf, end, ry, " ", Style::default().bg(th.bg), end + 1);
            }
        }
        let fy = rows_y + PALETTES.len() as u16;
        if fy < inner.bottom() + 1 {
            crate::ui::put(
                buf,
                inner.x,
                fy.min(inner.bottom()),
                footer,
                Style::default().fg(t.dim).bg(t.surface),
                inner.right(),
            );
        }
        if let Some(pm) = self.theme_picker.as_mut() {
            pm.rows = Some(Rect::new(x, rows_y, w, PALETTES.len() as u16));
        }
    }
}
