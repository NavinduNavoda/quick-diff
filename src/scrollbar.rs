//! The diff pane's vertical scrollbar: click the track to page, drag the
//! thumb to scroll.

use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::app::{App, Hit};

/// Thumb position and size on a track of `track` rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thumb {
    pub top: u16,
    pub len: u16,
}

/// Where the thumb goes for `scroll` of `total` rows with `view` visible.
pub fn thumb(total: usize, view: usize, scroll: usize, track: u16) -> Thumb {
    let track_u = track.max(1) as usize;
    let len = ((view * track_u) as f64 / total.max(1) as f64).round() as usize;
    let len = len.clamp(1, track_u);
    let max_scroll = total.saturating_sub(view).max(1);
    let room = track_u - len;
    let top = (scroll.min(max_scroll) * room + max_scroll / 2) / max_scroll;
    Thumb {
        top: top.min(room) as u16,
        len: len as u16,
    }
}

/// The scroll offset that puts the thumb's top at `top`.
pub fn scroll_for(top: i32, total: usize, view: usize, track: u16) -> usize {
    let t = thumb(total, view, 0, track);
    let room = (track.saturating_sub(t.len)) as i32;
    if room <= 0 {
        return 0;
    }
    let max_scroll = total.saturating_sub(view);
    let top = top.clamp(0, room) as usize;
    (top * max_scroll + room as usize / 2) / room as usize
}

/// The scrollbar as drawn last (for mouse hits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub x: u16,
    pub y: u16,
    pub h: u16,
    pub thumb: Thumb,
}

impl App {
    /// Whether the diff pane's content is taller than the view.
    pub fn scrollbar_needed(&self) -> bool {
        self.total_rows() > self.diff_rows_height()
    }

    /// Draw the scrollbar in column `x`, rows `y..y+h`.
    pub fn render_scrollbar(&mut self, buf: &mut TBuf, x: u16, y: u16, h: u16) {
        let t = self.theme.clone();
        let th = thumb(self.total_rows(), h as usize, self.scroll_y, h);
        let thumb_c = if self.dragging_scrollbar {
            t.dim
        } else {
            t.lineno
        };
        for r in 0..h {
            let on = r >= th.top && r < th.top + th.len;
            let (sym, st) = if on {
                ("█", Style::default().fg(thumb_c).bg(t.bg))
            } else {
                ("│", Style::default().fg(t.border).bg(t.bg))
            };
            crate::ui::put(buf, x, y + r, sym, st, x + 1);
        }
        self.scrollbar = Some(Bar { x, y, h, thumb: th });
        self.hits.push((Rect::new(x, y, 1, h), Hit::Scrollbar));
    }

    /// A click on the scrollbar: page towards it, or grab the thumb.
    pub fn scrollbar_click(&mut self, y: u16) {
        let Some(bar) = self.scrollbar else { return };
        self.ensure_view();
        let r = y.saturating_sub(bar.y);
        let page = ((self.diff_rows_height() as f32) * 0.8).max(1.0) as isize;
        if r < bar.thumb.top {
            self.scroll_by(-page);
        } else if r >= bar.thumb.top + bar.thumb.len {
            self.scroll_by(page);
        } else {
            self.dragging_scrollbar = true;
            self.scrollbar_grab = r - bar.thumb.top;
        }
        self.needs_render = true;
    }

    /// Dragging the thumb: keep the grabbed point under the mouse.
    pub fn scrollbar_drag(&mut self, y: u16) {
        let Some(bar) = self.scrollbar else { return };
        let top = y as i32 - bar.y as i32 - self.scrollbar_grab as i32;
        self.scroll_y = scroll_for(top, self.total_rows(), bar.h as usize, bar.h);
        self.needs_render = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_geometry() {
        // 300 rows, 30 visible, 30-row track: thumb is 3 rows
        assert_eq!(thumb(300, 30, 0, 30), Thumb { top: 0, len: 3 });
        assert_eq!(thumb(300, 30, 270, 30), Thumb { top: 27, len: 3 });
        assert_eq!(thumb(300, 30, 135, 30).top, 14);
        // overscroll (next-change navigation) pins it to the bottom
        assert_eq!(thumb(300, 30, 299, 30).top, 27);
        // huge files keep a 1-row thumb
        assert_eq!(thumb(1_000_000, 30, 0, 30).len, 1);
        // barely longer than the view: big thumb
        assert_eq!(thumb(31, 30, 1, 30), Thumb { top: 1, len: 29 });
    }

    #[test]
    fn drag_maps_back_to_scroll() {
        assert_eq!(scroll_for(0, 300, 30, 30), 0);
        assert_eq!(scroll_for(27, 300, 30, 30), 270);
        assert_eq!(scroll_for(99, 300, 30, 30), 270);
        assert_eq!(scroll_for(-5, 300, 30, 30), 0);
        for top in 0..=27u16 {
            let s = scroll_for(top as i32, 300, 30, 30);
            assert_eq!(thumb(300, 30, s, 30).top, top);
        }
    }
}
