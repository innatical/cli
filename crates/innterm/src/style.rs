use std::{
    fmt::{self, Display},
    sync::LazyLock,
};

use anstyle::{AnsiColor, Color, RgbColor, Style};
use clap::builder::Styles;

const ACCENT: RgbColor = RgbColor(0x3d, 0x8b, 0xff);

static ACCENT_COLOR: LazyLock<Color> =
    LazyLock::new(
        || match std::env::var("COLORTERM").is_ok_and(|depth| matches!(depth.as_str(), "truecolor" | "24bit")) {
            true => ACCENT.into(),
            false => AnsiColor::BrightBlue.into(),
        },
    );

/// Text in a style, which is stripped again where colors are off.
pub struct Paint<T>(Style, T);

impl<T: Display> Display for Paint<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}{:#}", self.0, self.1, self.0)
    }
}

impl<T> Paint<T> {
    pub fn bold(self) -> Self {
        Self(self.0.bold(), self.1)
    }
}

fn paint<T>(color: impl Into<Color>, text: T) -> Paint<T> {
    Paint(Style::new().fg_color(Some(color.into())), text)
}

/// Something to look for or type: a name, path, version or command.
pub fn accent<T: Display>(text: T) -> Paint<T> {
    paint(*ACCENT_COLOR, text)
}

pub fn bold<T: Display>(text: T) -> Paint<T> {
    Paint(Style::new().bold(), text)
}

pub fn dim<T: Display>(text: T) -> Paint<T> {
    Paint(Style::new().dimmed(), text)
}

pub fn green<T: Display>(text: T) -> Paint<T> {
    paint(AnsiColor::Green, text)
}

pub fn yellow<T: Display>(text: T) -> Paint<T> {
    paint(AnsiColor::Yellow, text)
}

pub fn red<T: Display>(text: T) -> Paint<T> {
    paint(AnsiColor::Red, text)
}

/// Clap's help and errors in the same colors, for `#[command(styles = innterm::styles())]`.
pub fn styles() -> Styles {
    let accent = Style::new().fg_color(Some(*ACCENT_COLOR));
    Styles::styled()
        .header(Style::new().bold())
        .usage(Style::new().bold())
        .literal(accent)
        .placeholder(Style::new().dimmed())
        .valid(accent)
        .invalid(AnsiColor::Yellow.on_default())
        .error(AnsiColor::Red.on_default().bold())
}

/// Ratatui would draw a painted text's color codes as they are.
pub(crate) fn plain_text(text: impl Display) -> String {
    anstream::adapter::strip_str(&text.to_string()).to_string()
}

pub(crate) fn accent_ratatui() -> ratatui::style::Color {
    match *ACCENT_COLOR {
        Color::Rgb(RgbColor(r, g, b)) => ratatui::style::Color::Rgb(r, g, b),
        _ => ratatui::style::Color::LightBlue,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paints_and_strips() {
        let painted = format!("{} {}", green("✓"), accent("1.2.3").bold());
        assert!(painted.contains("\x1b[32m✓\x1b[0m"), "{painted:?}");
        assert_eq!(anstream::adapter::strip_str(&painted).to_string(), "✓ 1.2.3");
    }
}
