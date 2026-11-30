//! The integrated terminal: a shell on a PTY (portable-pty), its screen
//! emulated with vt100, drawn in a panel at the bottom. Ctrl+J toggles it.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use tokio::sync::mpsc::UnboundedSender;

use crate::app::Msg;
use crate::theme::Theme;

/// Lines of scrollback kept per terminal.
pub const SCROLLBACK: usize = 5000;

/// A running shell (or, in tests, just the emulated screen).
pub struct Term {
    pub parser: vt100::Parser,
    pty: Option<Pty>,
    /// Session id; output from an older session is ignored.
    pub id: u64,
}

struct Pty {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).expect("non-zero")
}

impl Term {
    /// A screen with no process behind it (tests, snapshots).
    #[cfg(test)]
    pub fn detached(rows: u16, cols: u16) -> Term {
        Term {
            parser: vt100::Parser::new(nz(rows), nz(cols), SCROLLBACK),
            pty: None,
            id: 0,
        }
    }

    /// Start `shell` (or the user's default shell) in `cwd`. Output arrives
    /// as `Msg::TermOutput`, and `Msg::TermExited` when the shell ends.
    pub fn spawn(
        cwd: &Path,
        shell: Option<&str>,
        rows: u16,
        cols: u16,
        id: u64,
        tx: UnboundedSender<Msg>,
    ) -> anyhow::Result<Term> {
        let pair = native_pty_system().openpty(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut cmd = match shell {
            Some(s) => CommandBuilder::new(s),
            None => CommandBuilder::new_default_prog(),
        };
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("QUICKDIFF_TERMINAL", "1");
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        std::thread::Builder::new()
            .name("quickdiff-term".into())
            .spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send(Msg::TermOutput(id, buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = tx.send(Msg::TermExited(id));
            })?;
        Ok(Term {
            parser: vt100::Parser::new(nz(rows), nz(cols), SCROLLBACK),
            pty: Some(Pty {
                master: pair.master,
                writer,
                child,
            }),
            id,
        })
    }

    pub fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    pub fn write(&mut self, bytes: &[u8]) {
        if let Some(p) = self.pty.as_mut() {
            let _ = p.writer.write_all(bytes);
            let _ = p.writer.flush();
        }
        // Typing jumps back to the live screen.
        self.parser.screen_mut().set_scrollback(0);
    }

    pub fn size(&self) -> (u16, u16) {
        let (r, c) = self.parser.screen().size();
        (r.get(), c.get())
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        if self.size() == (rows.max(1), cols.max(1)) {
            return;
        }
        self.parser.set_size(nz(rows), nz(cols));
        if let Some(p) = self.pty.as_ref() {
            let _ = p.master.resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }

    /// Scroll back (positive) or forward through history.
    pub fn scroll(&mut self, delta: isize) {
        let s = self.parser.screen_mut();
        let cur = s.scrollback() as isize;
        s.set_scrollback((cur + delta).max(0) as usize);
    }

    /// Paste, bracketed when the program asked for it.
    pub fn paste(&mut self, text: &str) {
        let bracketed = self.parser.screen().bracketed_paste();
        let mut out = Vec::new();
        if bracketed {
            out.extend_from_slice(b"\x1b[200~");
        }
        out.extend_from_slice(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
        if bracketed {
            out.extend_from_slice(b"\x1b[201~");
        }
        self.write(&out);
    }

    pub fn kill(&mut self) {
        if let Some(p) = self.pty.as_mut() {
            let _ = p.child.kill();
        }
    }

    /// Draw the screen into `area`; returns the cursor cell when it's shown.
    pub fn render(&self, buf: &mut TBuf, area: Rect, t: &Theme) -> Option<(u16, u16)> {
        let screen = self.parser.screen();
        let conv = |c: vt100::Color, default: Color| match c {
            vt100::Color::Default => default,
            vt100::Color::Idx(i) => Color::Indexed(i),
            vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
        };
        for row in 0..area.height {
            for col in 0..area.width {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let mut fg = conv(cell.fgcolor(), t.text);
                let mut bg = conv(cell.bgcolor(), t.bg);
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let mut style = Style::default().fg(fg).bg(bg);
                if cell.bold() {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if cell.italic() {
                    style = style.add_modifier(Modifier::ITALIC);
                }
                if cell.underline() {
                    style = style.add_modifier(Modifier::UNDERLINED);
                }
                let sym = if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                };
                let x = area.x + col;
                let w = if cell.is_wide() { 2 } else { 1 };
                crate::ui::put(buf, x, area.y + row, sym, style, (x + w).min(area.right()));
            }
        }
        if screen.hide_cursor() || screen.scrollback() > 0 {
            return None;
        }
        let (r, c) = screen.cursor_position();
        (r < area.height && c < area.width).then_some((area.x + c, area.y + r))
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Bytes a key sends to a program running in a terminal.
pub fn encode_key(k: KeyEvent, app_cursor: bool) -> Option<Vec<u8>> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
    // xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl
    let m = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let csi_letter = |c: char| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{c}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{n};{m}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let mut out = match k.code {
        KeyCode::Char(c) => {
            if ctrl {
                let l = c.to_ascii_lowercase();
                let b = match l {
                    'a'..='z' => (l as u8) - b'a' + 1,
                    ' ' | '@' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '7' | '/' => 0x1f,
                    '8' | '?' => 0x7f,
                    _ => return None,
                };
                vec![b]
            } else {
                c.to_string().into_bytes()
            }
        }
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => {
            if ctrl {
                vec![0x08]
            } else {
                vec![0x7f]
            }
        }
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => csi_letter('A'),
        KeyCode::Down => csi_letter('B'),
        KeyCode::Right => csi_letter('C'),
        KeyCode::Left => csi_letter('D'),
        KeyCode::Home => csi_letter('H'),
        KeyCode::End => csi_letter('F'),
        KeyCode::Insert => tilde(2),
        KeyCode::Delete => tilde(3),
        KeyCode::PageUp => tilde(5),
        KeyCode::PageDown => tilde(6),
        KeyCode::F(n @ 1..=4) => {
            let c = b"PQRS"[n as usize - 1] as char;
            if m > 1 {
                format!("\x1b[1;{m}{c}").into_bytes()
            } else {
                format!("\x1bO{c}").into_bytes()
            }
        }
        KeyCode::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        _ => return None,
    };
    // Alt+key: ESC prefix (for plain characters and control bytes).
    if alt
        && matches!(
            k.code,
            KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Enter
        )
    {
        out.insert(0, 0x1b);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyEventState};

    fn k(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: m,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn encodes_keys() {
        let n = KeyModifiers::NONE;
        let c = KeyModifiers::CONTROL;
        assert_eq!(encode_key(k(KeyCode::Char('a'), n), false).unwrap(), b"a");
        assert_eq!(
            encode_key(k(KeyCode::Char('é'), n), false).unwrap(),
            "é".as_bytes()
        );
        assert_eq!(
            encode_key(k(KeyCode::Char('c'), c), false).unwrap(),
            b"\x03"
        );
        assert_eq!(
            encode_key(k(KeyCode::Char('D'), c), false).unwrap(),
            b"\x04"
        );
        assert_eq!(
            encode_key(k(KeyCode::Char(' '), c), false).unwrap(),
            b"\x00"
        );
        assert_eq!(
            encode_key(k(KeyCode::Char('b'), KeyModifiers::ALT), false).unwrap(),
            b"\x1bb"
        );
        assert_eq!(encode_key(k(KeyCode::Enter, n), false).unwrap(), b"\r");
        assert_eq!(
            encode_key(k(KeyCode::Backspace, n), false).unwrap(),
            b"\x7f"
        );
        assert_eq!(encode_key(k(KeyCode::Up, n), false).unwrap(), b"\x1b[A");
        assert_eq!(encode_key(k(KeyCode::Up, n), true).unwrap(), b"\x1bOA");
        assert_eq!(
            encode_key(k(KeyCode::Right, c), false).unwrap(),
            b"\x1b[1;5C"
        );
        assert_eq!(
            encode_key(k(KeyCode::Delete, n), false).unwrap(),
            b"\x1b[3~"
        );
        assert_eq!(
            encode_key(k(KeyCode::PageUp, KeyModifiers::SHIFT), false).unwrap(),
            b"\x1b[5;2~"
        );
        assert_eq!(encode_key(k(KeyCode::F(1), n), false).unwrap(), b"\x1bOP");
        assert_eq!(
            encode_key(k(KeyCode::F(12), n), false).unwrap(),
            b"\x1b[24~"
        );
        assert_eq!(
            encode_key(k(KeyCode::BackTab, KeyModifiers::SHIFT), false).unwrap(),
            b"\x1b[Z"
        );
    }

    #[test]
    fn renders_colors_and_cursor() {
        let mut t = Term::detached(3, 20);
        t.process(b"\x1b[31mred\x1b[0m \x1b[1;7mrev\x1b[0m\r\nok");
        let theme = Theme::new(&Default::default(), true);
        let mut buf = TBuf::empty(Rect::new(0, 0, 20, 3));
        let cur = t.render(&mut buf, Rect::new(0, 0, 20, 3), &theme);
        assert_eq!(buf[(0, 0)].symbol(), "r");
        assert_eq!(buf[(0, 0)].fg, Color::Indexed(1));
        assert_eq!(buf[(4, 0)].bg, theme.text, "inverse swaps colors");
        assert!(buf[(4, 0)].modifier.contains(Modifier::BOLD));
        assert_eq!(cur, Some((2, 1)));
        // scrolled back: no cursor
        for i in 0..10 {
            t.process(format!("line {i}\r\n").as_bytes());
        }
        t.scroll(3);
        assert_eq!(t.render(&mut buf, Rect::new(0, 0, 20, 3), &theme), None);
    }
}
