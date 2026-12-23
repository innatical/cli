use std::{
    fmt::Display,
    io::{IsTerminal, stderr},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use ratatui::{
    Frame,
    crossterm::{
        cursor::MoveToColumn,
        execute, terminal,
        terminal::{Clear, ClearType},
    },
    layout::{Constraint, Layout, Position},
    style::{Style, Stylize},
    symbols::line::{HORIZONTAL, THICK_HORIZONTAL},
    text::{Line, Span},
    widgets::LineGauge,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    accent, dim, done, eprint,
    inline::{Inline, basic},
    step,
    style::{accent_ratatui, plain_text},
};

const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const BAR: usize = 24;

#[derive(Default)]
struct State {
    stop: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

/// A line that spins while something slow happens, with a bar once [`Self::set`] says how far along it is. It
/// disappears when it's dropped. Without a terminal it prints its message once, so logs still show what happened.
///
/// Nothing else should be printed while it's running.
pub struct Progress {
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

impl Progress {
    pub fn start(message: impl Display) -> Self {
        let state = Arc::new(State::default());
        if !stderr().is_terminal() || basic() {
            step(message);
            return Self { state, thread: None };
        }
        let message = plain_text(message);
        let shared = state.clone();
        let mut inline = Inline::open(1);
        let thread = thread::spawn(move || {
            for frame in FRAMES.iter().cycle() {
                if shared.stop.load(Relaxed) {
                    break;
                }
                let (done, total) = (shared.done.load(Relaxed), shared.total.load(Relaxed));
                match &mut inline {
                    Some(inline) => {
                        let _ = inline.draw(|area| draw(area, *frame, &message, done, total));
                    }
                    None => {
                        let width = terminal::size().map_or(80, |(width, _)| width.into());
                        clear();
                        eprint!("{}", line(*frame, &message, done, total, width));
                    }
                }
                thread::park_timeout(Duration::from_millis(80));
            }
            if inline.is_none() {
                clear();
            }
        });
        Self {
            state,
            thread: Some(thread),
        }
    }

    /// How many bytes are done, out of how many.
    pub fn set(&self, done: u64, total: u64) {
        self.state.done.store(done, Relaxed);
        self.state.total.store(total, Relaxed);
    }

    /// Replaces the line with `message` and a ✓.
    pub fn done(self, message: impl Display) {
        drop(self);
        done(message);
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.state.stop.store(true, Relaxed);
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn clear() {
    let _ = execute!(stderr(), MoveToColumn(0), Clear(ClearType::CurrentLine));
}

fn draw(frame: &mut Frame, spinner: char, message: &str, done: u64, total: u64) {
    let area = frame.area();
    let accent = Style::new().fg(accent_ratatui());
    // Ratatui hides the cursor unless it's placed, and Ctrl-C would leave it hidden.
    frame.set_cursor_position(Position::new(area.x, area.y));
    let text = Line::from(vec![Span::styled(format!("{spinner} "), accent), message.into()]);
    let size = format!("{} / {} MB", megabytes(done.min(total)), megabytes(total));
    let needed = text.width() + BAR + size.width() + 4;
    if total == 0 || needed > area.width.into() {
        frame.render_widget(text, area);
        return;
    }
    let [left, middle, right] = Layout::horizontal([
        Constraint::Length(text.width() as u16),
        Constraint::Max(60),
        Constraint::Length(size.width() as u16),
    ])
    .spacing(2)
    .areas(area);
    let ratio = done.min(total) as f64 / total as f64;
    let gauge = LineGauge::default()
        .ratio(ratio)
        .label(format!("{:>3.0}%", ratio * 100.0))
        .filled_symbol(THICK_HORIZONTAL)
        .unfilled_symbol(HORIZONTAL)
        .filled_style(accent)
        .unfilled_style(Style::new().dim());
    frame.render_widget(text, left);
    frame.render_widget(gauge, middle);
    frame.render_widget(size.dim(), right);
}

fn line(frame: char, message: &str, done: u64, total: u64, width: usize) -> String {
    let room = width.saturating_sub(3);
    let spinning = |message: &str| format!("{} {message}", accent(frame));
    if total == 0 {
        return spinning(&fit(message, room));
    }
    let size = format!("{} / {} MB", megabytes(done.min(total)), megabytes(total));
    if message.width() + BAR + size.width() + 4 > room {
        return spinning(&fit(message, room));
    }
    let filled = (done.min(total) as f64 / total as f64 * BAR as f64).round() as usize;
    format!(
        "{}  {}{}  {}",
        spinning(message),
        accent("━".repeat(filled)),
        dim("─".repeat(BAR - filled)),
        dim(size)
    )
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e6)
}

fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut used = 1;
    let kept = text.chars().take_while(|c| {
        used += c.width().unwrap_or(0);
        used <= width
    });
    kept.chain(['…']).collect()
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;

    fn plain(message: &str, done: u64, total: u64, width: usize) -> String {
        anstream::adapter::strip_str(&line('⠋', message, done, total, width)).to_string()
    }

    #[test]
    fn shows_a_bar_when_it_fits() {
        assert_eq!(
            plain("Downloading", 5_000_000, 10_000_000, 80),
            format!("⠋ Downloading  {}{}  5.0 / 10.0 MB", "━".repeat(12), "─".repeat(12))
        );
        assert_eq!(plain("Downloading", 5, 10, 30), "⠋ Downloading");
        assert_eq!(plain("Downloading", 0, 0, 80), "⠋ Downloading");
        assert!(plain("Downloading", 20, 10, 80).contains(&"━".repeat(BAR)));
    }

    #[test]
    fn draws_a_bar_when_it_fits() {
        let screen = |width, total| {
            let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
            terminal.draw(|frame| draw(frame, '⠋', "Downloading", 5_000_000, total)).unwrap();
            let buffer = terminal.backend().buffer();
            (0..width)
                .map(|x| buffer[(x, 0)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        };
        let wide = screen(60, 10_000_000);
        assert!(wide.starts_with("⠋ Downloading   50% ━"), "{wide}");
        assert!(wide.ends_with("─  5.0 / 10.0 MB"), "{wide}");
        assert!(wide.matches('━').count().abs_diff(wide.matches('─').count()) <= 1, "{wide}");
        assert_eq!(screen(40, 10_000_000), "⠋ Downloading");
        assert_eq!(screen(60, 0), "⠋ Downloading");
    }

    #[test]
    fn painted_messages_lose_their_color_codes() {
        let message = plain_text(format!("Uploading {}", accent("a.dmg")));
        assert_eq!(message, "Uploading a.dmg");
        assert_eq!(plain(&message, 0, 0, 80), "⠋ Uploading a.dmg");
    }

    #[test]
    fn never_wraps() {
        for width in 4..80 {
            assert!(plain("Downloading 日本語 and more", 1, 2, width).width() < width, "{width}");
        }
    }
}
