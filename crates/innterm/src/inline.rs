//! Ratatui in a few lines below the cursor, and whether this terminal can do that.

use std::{
    env,
    io::{IsTerminal, Stderr, stderr, stdin, stdout},
    sync::LazyLock,
};

use anyhow::Result;
use ratatui::{Frame, Terminal, TerminalOptions, Viewport, backend::CrosstermBackend, crossterm::cursor};

/// Whether the terminal says where its cursor is, which Ratatui needs. Some never answer, so it's only asked once.
static ANSWERS: LazyLock<bool> = LazyLock::new(|| cursor::position().is_ok());

/// Whether Ratatui can draw here. Everything has a plainer version for where it can't, or where `INNTERM_PLAIN` is set.
pub fn supported() -> bool {
    let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    stdin().is_terminal()
        && stdout().is_terminal()
        && stderr().is_terminal()
        && !set("INNTERM_PLAIN")
        && !set("CI")
        && !basic()
        && in_foreground()
        && *ANSWERS
}

/// Whether the terminal can't move its cursor or clear a line.
pub fn basic() -> bool {
    match env::var("TERM") {
        Ok(term) => term.is_empty() || term == "dumb",
        Err(_) => cfg!(unix),
    }
}

/// Asking for the cursor from a background job would suspend it.
fn in_foreground() -> bool {
    #[cfg(unix)]
    {
        rustix::termios::tcgetpgrp(stdin()).is_ok_and(|group| group == rustix::process::getpgrp())
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Lines that are erased again when this is dropped.
pub struct Inline(Terminal<CrosstermBackend<Stderr>>);

impl Inline {
    /// `None` when the terminal can't do it, so the caller should fall back.
    pub fn open(height: u16) -> Option<Self> {
        if !supported() {
            return None;
        }
        let viewport = Viewport::Inline(height);
        Terminal::with_options(CrosstermBackend::new(stderr()), TerminalOptions { viewport })
            .ok()
            .map(Self)
    }

    pub fn draw(&mut self, draw: impl FnOnce(&mut Frame)) -> Result<()> {
        self.0.draw(draw)?;
        Ok(())
    }
}

impl Drop for Inline {
    fn drop(&mut self) {
        let top = self.0.get_frame().area().as_position();
        let _ = self.0.clear();
        let _ = self.0.set_cursor_position(top);
        let _ = self.0.show_cursor();
    }
}
