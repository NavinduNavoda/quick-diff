//! Terminal setup and teardown. `restore()` is safe to call more than once
//! and from the panic hook.

use std::io::{self, Stdout, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::{SetCursorStyle, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;

pub use crate::backend::QdBackend;

pub type Term = Terminal<QdBackend<Stdout>>;

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn enter(title: &str) -> io::Result<()> {
    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(
        out,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES),
        SetTitle(title),
    )?;
    ACTIVE.store(true, Ordering::SeqCst);
    Ok(())
}

pub fn setup(title: &str) -> io::Result<Term> {
    enter(title)?;
    let backend = QdBackend::new(io::stdout());
    let mut t = Terminal::new(backend)?;
    t.hide_cursor()?;
    t.clear()?;
    Ok(t)
}

/// Leave the alternate screen, show the cursor, disable raw mode and turn
/// mouse capture off.
pub fn restore() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut out = io::stdout();
    let _ = execute!(
        out,
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste,
        DisableMouseCapture,
        SetCursorStyle::DefaultUserShape,
        LeaveAlternateScreen,
        Show,
    );
    // Reset the cursor color (OSC 112).
    let _ = out.write_all(b"\x1b]112\x07");
    let _ = out.flush();
    let _ = disable_raw_mode();
}

/// Suspend with SIGTSTP (Ctrl+Z) and come back cleanly on SIGCONT.
pub fn suspend(t: &mut Term, title: &str) -> io::Result<()> {
    restore();
    // SAFETY: raising a signal on our own process; the default SIGTSTP action
    // stops it, and execution resumes here on SIGCONT.
    unsafe {
        libc::raise(libc::SIGTSTP);
    }
    enter(title)?;
    t.clear()?;
    Ok(())
}

pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        default(info);
    }));
}
