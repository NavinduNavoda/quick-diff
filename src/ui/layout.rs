//! Pane rects and the narrow/tiny breakpoints (spec §6.2–6.3).

use ratatui::layout::Rect;

/// Below this width the layout is narrow.
pub const NARROW: u16 = 90;
/// Below this width the layout is tiny.
pub const TINY: u16 = 58;
pub const MIN_TREE: u16 = 24;
/// Smallest terminal panel (header + 3 rows) and smallest pane height left.
pub const TERM_MIN: u16 = 4;
pub const MIN_PANES: u16 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub width: u16,
    pub height: u16,
    pub narrow: bool,
    pub tiny: bool,
    /// The Files pane (title row included), when shown.
    pub tree: Option<Rect>,
    /// Column of the `│` divider right of the tree.
    pub divider: Option<u16>,
    /// The diff pane (title row included).
    pub diff: Rect,
    /// Row of the `─` separator above the bottom bar.
    pub sep_y: u16,
    /// Row of the bottom bar.
    pub bar_y: u16,
    /// The tree is drawn over the diff (narrow layouts).
    pub overlay: bool,
    /// Height of the tree/diff panes (excluding the terminal panel).
    pub pane_h: u16,
    /// The terminal panel (header row included), when open.
    pub term: Option<Rect>,
}

/// Clamp a tree width to [24, 60% of the screen].
pub fn clamp_tree_width(w: u16, screen: u16) -> u16 {
    let max = ((screen as u32 * 60) / 100) as u16;
    w.min(max.max(MIN_TREE)).max(MIN_TREE)
}

impl Layout {
    pub fn compute(
        w: u16,
        h: u16,
        tree_visible: bool,
        overlay_open: bool,
        tree_width: u16,
    ) -> Layout {
        let narrow = w < NARROW;
        let tiny = w < TINY;
        let pane_h = h.saturating_sub(2);
        let mut l = Layout {
            width: w,
            height: h,
            narrow,
            tiny,
            tree: None,
            divider: None,
            diff: Rect::new(0, 0, w, pane_h),
            sep_y: h.saturating_sub(2),
            bar_y: h.saturating_sub(1),
            overlay: false,
            pane_h,
            term: None,
        };
        if !narrow && tree_visible {
            let tw = clamp_tree_width(tree_width, w);
            l.tree = Some(Rect::new(0, 0, tw, pane_h));
            l.divider = Some(tw);
            l.diff = Rect::new(tw + 1, 0, w.saturating_sub(tw + 1), pane_h);
        } else if narrow && overlay_open {
            let tw = tree_width.max(MIN_TREE).min(w.saturating_sub(1));
            l.tree = Some(Rect::new(0, 0, tw, pane_h));
            l.divider = Some(tw);
            l.overlay = true;
        }
        l
    }

    pub fn pane_height(&self) -> u16 {
        self.pane_h
    }

    /// Make room for a terminal panel of `rows` rows (header included) above
    /// the bottom separator, keeping at least 5 rows for the panes.
    pub fn with_terminal(mut self, rows: u16) -> Layout {
        let avail = self.height.saturating_sub(2);
        let rows = rows
            .min(avail.saturating_sub(MIN_PANES))
            .max(TERM_MIN.min(avail));
        if rows < 2 {
            return self;
        }
        self.pane_h = avail - rows;
        self.term = Some(Rect::new(0, self.pane_h, self.width, rows));
        for r in [self.tree.as_mut(), Some(&mut self.diff)]
            .into_iter()
            .flatten()
        {
            r.height = self.pane_h;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_and_narrow() {
        let l = Layout::compute(120, 40, true, false, 34);
        assert!(!l.narrow);
        assert_eq!(l.tree, Some(Rect::new(0, 0, 34, 38)));
        assert_eq!(l.divider, Some(34));
        assert_eq!(l.diff, Rect::new(35, 0, 85, 38));
        let l = Layout::compute(70, 30, true, false, 34);
        assert!(l.narrow && !l.tiny);
        assert_eq!(l.tree, None);
        assert_eq!(l.diff.width, 70);
        let l = Layout::compute(70, 30, true, true, 34);
        assert!(l.overlay);
        assert_eq!(l.divider, Some(34));
        assert!(Layout::compute(50, 20, true, false, 34).tiny);
    }

    #[test]
    fn terminal_panel() {
        let l = Layout::compute(120, 40, true, false, 34).with_terminal(12);
        assert_eq!(l.term, Some(Rect::new(0, 26, 120, 12)));
        assert_eq!(l.pane_height(), 26);
        assert_eq!(l.tree.unwrap().height, 26);
        assert_eq!(l.diff.height, 26);
        // never squeezes the panes below 5 rows
        let l = Layout::compute(120, 12, true, false, 34).with_terminal(30);
        assert_eq!(l.pane_height(), 5);
        assert_eq!(l.term.unwrap().height, 5);
    }

    #[test]
    fn clamps_width() {
        assert_eq!(clamp_tree_width(10, 120), 24);
        assert_eq!(clamp_tree_width(100, 120), 72);
        assert_eq!(clamp_tree_width(34, 120), 34);
    }
}
