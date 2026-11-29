//! A ratatui backend over crossterm that also knows undercurl.
//!
//! ratatui has no undercurl modifier, so `Modifier::RAPID_BLINK` (which
//! quickdiff never uses for blinking) means "undercurl": it is written as
//! `CSI 4:3 m` when the terminal supports it, or a plain underline otherwise.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::style::{Color as CColor, Print, SetBackgroundColor, SetForegroundColor};
use crossterm::terminal::{self, Clear};
use crossterm::{execute, queue};
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::{Color, Modifier};

/// The modifier bit that means undercurl.
pub const UNDERCURL: Modifier = Modifier::RAPID_BLINK;

static UNDERCURL_OK: AtomicBool = AtomicBool::new(false);
static UNDERLINE_COLOR_OK: AtomicBool = AtomicBool::new(false);

/// Guess terminal support for undercurl and colored underlines. There's no
/// reliable query, so go by the terminal's identity.
pub fn detect_caps() {
    let term = std::env::var("TERM").unwrap_or_default();
    let prog = std::env::var("TERM_PROGRAM").unwrap_or_default();
    let known = [
        "kitty",
        "wezterm",
        "foot",
        "alacritty",
        "ghostty",
        "contour",
    ];
    let ok = known
        .iter()
        .any(|k| term.contains(k) || prog.to_lowercase().contains(k))
        || std::env::var("VTE_VERSION").is_ok_and(|v| v.parse::<u32>().unwrap_or(0) >= 5102)
        || std::env::var("KITTY_WINDOW_ID").is_ok()
        || std::env::var("WEZTERM_EXECUTABLE").is_ok();
    set_caps(ok, ok);
}

pub fn set_caps(undercurl: bool, underline_color: bool) {
    UNDERCURL_OK.store(undercurl, Ordering::Relaxed);
    UNDERLINE_COLOR_OK.store(underline_color, Ordering::Relaxed);
}

pub fn underline_color_supported() -> bool {
    UNDERLINE_COLOR_OK.load(Ordering::Relaxed)
}

fn cc(c: Color) -> CColor {
    match c {
        Color::Reset => CColor::Reset,
        Color::Black => CColor::Black,
        Color::Red => CColor::DarkRed,
        Color::Green => CColor::DarkGreen,
        Color::Yellow => CColor::DarkYellow,
        Color::Blue => CColor::DarkBlue,
        Color::Magenta => CColor::DarkMagenta,
        Color::Cyan => CColor::DarkCyan,
        Color::Gray => CColor::Grey,
        Color::DarkGray => CColor::DarkGrey,
        Color::LightRed => CColor::Red,
        Color::LightGreen => CColor::Green,
        Color::LightBlue => CColor::Blue,
        Color::LightYellow => CColor::Yellow,
        Color::LightMagenta => CColor::Magenta,
        Color::LightCyan => CColor::Cyan,
        Color::White => CColor::White,
        Color::Indexed(i) => CColor::AnsiValue(i),
        Color::Rgb(r, g, b) => CColor::Rgb { r, g, b },
    }
}

/// SGR for an underline color (`CSI 58`).
fn underline_color_sgr(c: Color) -> String {
    match c {
        Color::Reset => "\x1b[59m".into(),
        Color::Rgb(r, g, b) => format!("\x1b[58:2::{r}:{g}:{b}m"),
        Color::Indexed(i) => format!("\x1b[58:5:{i}m"),
        other => match cc(other) {
            CColor::AnsiValue(i) => format!("\x1b[58:5:{i}m"),
            _ => "\x1b[59m".into(),
        },
    }
}

fn modifier_sgr(from: Modifier, to: Modifier) -> String {
    let mut s = String::new();
    let removed = from - to;
    let added = to - from;
    if removed.intersects(Modifier::BOLD | Modifier::DIM) {
        s.push_str("\x1b[22m");
        if to.contains(Modifier::BOLD) {
            s.push_str("\x1b[1m");
        }
        if to.contains(Modifier::DIM) {
            s.push_str("\x1b[2m");
        }
    }
    if removed.contains(Modifier::ITALIC) {
        s.push_str("\x1b[23m");
    }
    if removed.intersects(Modifier::UNDERLINED | UNDERCURL) {
        s.push_str("\x1b[24m");
        if to.contains(Modifier::UNDERLINED) && !added.contains(Modifier::UNDERLINED) {
            s.push_str("\x1b[4m");
        }
    }
    if removed.contains(Modifier::REVERSED) {
        s.push_str("\x1b[27m");
    }
    if removed.contains(Modifier::CROSSED_OUT) {
        s.push_str("\x1b[29m");
    }
    if removed.contains(Modifier::HIDDEN) {
        s.push_str("\x1b[28m");
    }
    if removed.contains(Modifier::SLOW_BLINK) {
        s.push_str("\x1b[25m");
    }
    if added.contains(Modifier::BOLD) && !removed.intersects(Modifier::BOLD | Modifier::DIM) {
        s.push_str("\x1b[1m");
    }
    if added.contains(Modifier::DIM) && !removed.intersects(Modifier::BOLD | Modifier::DIM) {
        s.push_str("\x1b[2m");
    }
    if added.contains(Modifier::ITALIC) {
        s.push_str("\x1b[3m");
    }
    if added.contains(Modifier::UNDERLINED) {
        s.push_str("\x1b[4m");
    }
    if added.contains(UNDERCURL) {
        if UNDERCURL_OK.load(Ordering::Relaxed) {
            s.push_str("\x1b[4:3m");
        } else {
            s.push_str("\x1b[4m");
        }
    }
    if added.contains(Modifier::REVERSED) {
        s.push_str("\x1b[7m");
    }
    if added.contains(Modifier::CROSSED_OUT) {
        s.push_str("\x1b[9m");
    }
    if added.contains(Modifier::HIDDEN) {
        s.push_str("\x1b[8m");
    }
    if added.contains(Modifier::SLOW_BLINK) {
        s.push_str("\x1b[5m");
    }
    s
}

pub struct QdBackend<W: Write> {
    writer: W,
}

impl<W: Write> QdBackend<W> {
    pub fn new(writer: W) -> Self {
        QdBackend { writer }
    }

    pub fn writer_mut(&mut self) -> &mut W {
        &mut self.writer
    }
}

impl<W: Write> Write for QdBackend<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writer.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

impl<W: Write> Backend for QdBackend<W> {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let mut fg = Color::Reset;
        let mut bg = Color::Reset;
        let mut ul = Color::Reset;
        let mut modifier = Modifier::empty();
        let mut last: Option<(u16, u16)> = None;
        let ul_ok = UNDERLINE_COLOR_OK.load(Ordering::Relaxed);
        for (x, y, cell) in content {
            if !matches!(last, Some((lx, ly)) if x == lx + 1 && y == ly) {
                queue!(self.writer, MoveTo(x, y))?;
            }
            last = Some((x, y));
            if cell.modifier != modifier {
                let s = modifier_sgr(modifier, cell.modifier);
                self.writer.write_all(s.as_bytes())?;
                modifier = cell.modifier;
            }
            if cell.fg != fg {
                queue!(self.writer, SetForegroundColor(cc(cell.fg)))?;
                fg = cell.fg;
            }
            if cell.bg != bg {
                queue!(self.writer, SetBackgroundColor(cc(cell.bg)))?;
                bg = cell.bg;
            }
            if ul_ok && cell.underline_color != ul {
                self.writer
                    .write_all(underline_color_sgr(cell.underline_color).as_bytes())?;
                ul = cell.underline_color;
            }
            queue!(self.writer, Print(cell.symbol()))?;
        }
        self.writer.write_all(b"\x1b[0m")?;
        if ul_ok {
            self.writer.write_all(b"\x1b[59m")?;
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        execute!(self.writer, Hide)
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        execute!(self.writer, Show)
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        // Fullscreen only: never query the terminal (some don't answer, and
        // it costs a round trip at startup).
        Ok(Position { x: 0, y: 0 })
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let Position { x, y } = position.into();
        execute!(self.writer, MoveTo(x, y))
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        use crossterm::terminal::ClearType as C;
        execute!(
            self.writer,
            Clear(match clear_type {
                ClearType::All => C::All,
                ClearType::AfterCursor => C::FromCursorDown,
                ClearType::BeforeCursor => C::FromCursorUp,
                ClearType::CurrentLine => C::CurrentLine,
                ClearType::UntilNewLine => C::UntilNewLine,
            })
        )
    }

    fn size(&self) -> io::Result<Size> {
        let (width, height) = terminal::size()?;
        Ok(Size { width, height })
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        let w = terminal::window_size()?;
        Ok(WindowSize {
            columns_rows: Size {
                width: w.columns,
                height: w.rows,
            },
            pixels: Size {
                width: w.width,
                height: w.height,
            },
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undercurl_sgr() {
        set_caps(true, true);
        assert_eq!(modifier_sgr(Modifier::empty(), UNDERCURL), "\x1b[4:3m");
        assert_eq!(modifier_sgr(UNDERCURL, Modifier::empty()), "\x1b[24m");
        set_caps(false, false);
        assert_eq!(modifier_sgr(Modifier::empty(), UNDERCURL), "\x1b[4m");
        assert_eq!(
            modifier_sgr(Modifier::BOLD, Modifier::DIM),
            "\x1b[22m\x1b[2m"
        );
        assert_eq!(
            underline_color_sgr(Color::Rgb(1, 2, 3)),
            "\x1b[58:2::1:2:3m"
        );
    }
}
