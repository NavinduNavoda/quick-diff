//! The integrated terminal panel in the app: toggling with Ctrl+J, focus,
//! keys and paste, output, resizing and the panel header.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use crate::app::{App, Focus, Hit};
use crate::terminal::{Term, encode_key};
use crate::ui::layout::{MIN_PANES, TERM_MIN};

impl App {
    /// Default panel height: about a third of the screen.
    pub fn term_rows(&self) -> u16 {
        self.term_height
            .unwrap_or_else(|| (self.size.1 * 35 / 100).max(8))
    }

    pub fn is_ctrl_j(k: &KeyEvent) -> bool {
        k.code == KeyCode::Char('j') && k.modifiers == KeyModifiers::CONTROL
    }

    /// Ctrl+J: open the terminal (and focus it); hide it when it's focused;
    /// focus it when it's open but something else has focus.
    pub fn toggle_terminal(&mut self) {
        self.needs_render = true;
        if self.term_open && self.focus == Focus::Terminal {
            self.term_open = false;
            self.focus = self.focus_before_term;
            if self.focus == Focus::Tree && !self.tree_shown() {
                self.focus = Focus::Diff;
            }
            return;
        }
        self.leave_edit_mode();
        if self.focus != Focus::Terminal {
            self.focus_before_term = self.focus;
        }
        if self.term.is_none() && !self.start_terminal() {
            return;
        }
        self.term_open = true;
        self.focus = Focus::Terminal;
    }

    fn start_terminal(&mut self) -> bool {
        let l = self.layout_with_terminal(true);
        let body = l
            .term
            .map(|r| (r.height.saturating_sub(1), r.width))
            .unwrap_or((10, 80));
        self.term_seq += 1;
        match Term::spawn(
            &self.root,
            self.term_shell.as_deref(),
            body.0,
            body.1,
            self.term_seq,
            self.tx.clone(),
        ) {
            Ok(t) => {
                self.term = Some(t);
                true
            }
            Err(e) => {
                self.show_toast(&format!("can't start a terminal: {e}"));
                false
            }
        }
    }

    pub fn on_term_output(&mut self, id: u64, bytes: &[u8]) {
        if let Some(t) = self.term.as_mut()
            && t.id == id
        {
            t.process(bytes);
            if self.term_open {
                self.needs_render = true;
            }
        }
    }

    /// The shell exited: close the panel; the next Ctrl+J starts a new one.
    pub fn on_term_exited(&mut self, id: u64) {
        if self.term.as_ref().is_some_and(|t| t.id == id) {
            self.term = None;
            if self.term_open {
                self.term_open = false;
                if self.focus == Focus::Terminal {
                    self.focus = self.focus_before_term;
                }
                self.show_toast("terminal exited");
            }
            self.needs_render = true;
        }
    }

    /// Keys while the terminal has focus: everything goes to the shell.
    pub fn on_term_key(&mut self, k: KeyEvent) {
        let Some(t) = self.term.as_mut() else { return };
        let app_cursor = t.parser.screen().application_cursor();
        if let Some(bytes) = encode_key(k, app_cursor) {
            t.write(&bytes);
            self.needs_render = true;
        }
    }

    pub fn term_paste(&mut self, s: &str) {
        if let Some(t) = self.term.as_mut() {
            t.paste(s);
        }
    }

    pub fn term_wheel(&mut self, up: bool) {
        if let Some(t) = self.term.as_mut() {
            t.scroll(if up { 3 } else { -3 });
            self.needs_render = true;
        }
    }

    /// Dragging the panel's header row resizes it.
    pub fn drag_term(&mut self, y: u16) {
        let avail = self.size.1.saturating_sub(2);
        let rows = avail
            .saturating_sub(y)
            .clamp(TERM_MIN, avail.saturating_sub(MIN_PANES).max(TERM_MIN));
        if Some(rows) != self.term_height {
            self.term_height = Some(rows);
            self.ensure_selection_visible();
            self.needs_render = true;
        }
    }

    pub fn end_term_drag(&mut self) {
        self.dragging_term = false;
        self.state.term_height = self.term_height;
        self.save_state();
    }

    /// Draw the panel: a `─ Terminal ─` header (joined to the tree divider)
    /// and the shell's screen. Returns the cursor cell when focused.
    pub fn render_terminal(
        &mut self,
        buf: &mut TBuf,
        r: Rect,
        divider: Option<u16>,
    ) -> Option<(u16, u16)> {
        let t = self.theme.clone();
        let focused = self.focus == Focus::Terminal;
        let border = Style::default().fg(t.border);
        for x in r.x..r.right() {
            crate::ui::put(buf, x, r.y, "─", border, x + 1);
        }
        if let Some(dx) = divider {
            crate::ui::put(buf, dx, r.y, "┴", border, dx + 1);
        }
        let title_c = if focused { t.accent } else { t.dim };
        let tx = crate::ui::put(buf, r.x + 1, r.y, " ", border, r.right());
        let tx = crate::ui::put(
            buf,
            tx,
            r.y,
            "Terminal",
            Style::default().fg(title_c).add_modifier(Modifier::BOLD),
            r.right(),
        );
        crate::ui::put(buf, tx, r.y, " ", border, r.right());
        self.hits
            .push((Rect::new(r.x, r.y, r.width, 1), Hit::TermHeader));
        let body = Rect::new(r.x, r.y + 1, r.width, r.height.saturating_sub(1));
        self.hits.push((body, Hit::TermArea));
        let term = self.term.as_mut()?;
        term.resize(body.height, body.width);
        let cur = term.render(buf, body, &t);
        if focused { cur } else { None }
    }
}
