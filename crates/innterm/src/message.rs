use std::{fmt::Display, sync::OnceLock};

use crate::{accent, bold, dim, eprintln, green, red, yellow};

static TOOL: OnceLock<&'static str> = OnceLock::new();

/// Sets the tool's name, which titles its GitHub Actions annotations, and turns colors on in Actions logs.
pub fn init(tool: &'static str) {
    let _ = TOOL.set(tool);
    if in_github_actions() && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()) {
        anstream::ColorChoice::AlwaysAnsi.write_global();
    }
}

fn in_github_actions() -> bool {
    std::env::var("GITHUB_ACTIONS").is_ok_and(|value| value == "true")
}

/// Something that finished.
pub fn done(message: impl Display) {
    eprintln!("{} {message}", green("✓"));
}

/// Something starting.
pub fn step(message: impl Display) {
    eprintln!("{} {message}", accent("→"));
}

pub fn note(message: impl Display) {
    eprintln!("{} {message}", accent("note:").bold());
}

pub fn warn(message: impl Display) {
    eprintln!("{} {message}", yellow("warning:").bold());
    annotate("warning", &message.to_string());
}

/// Something wrong that doesn't stop the command by itself.
pub fn problem(message: impl Display) {
    eprintln!("{} {message}", red("✗"));
    annotate("error", &message.to_string());
}

/// The start of a block of explanation.
pub fn heading(message: impl Display) {
    eprintln!("\n{}", bold(message));
}

pub fn bullet(message: impl Display) {
    eprintln!("  {} {message}", dim("•"));
}

/// What to do next, after a command finished.
pub fn next(message: impl Display) {
    eprintln!("\n{} {message}", bold("Next:"));
}

/// The error a command failed with, and what caused it, one per line.
pub fn error(error: &anyhow::Error) {
    let mut chain = error.chain();
    let first = chain.next().map(ToString::to_string).unwrap_or_default();
    eprintln!("{} {first}", red("error:").bold());
    for cause in chain {
        eprintln!("  {} {cause}", dim("caused by:"));
    }
    annotate("error", &format!("{error:#}"));
}

/// Shows the message on a GitHub Actions run's summary page.
fn annotate(level: &str, message: &str) {
    if in_github_actions() {
        let message = message.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A");
        let message = anstream::adapter::strip_str(&message);
        std::eprintln!("::{level} title={}::{message}", TOOL.get().unwrap_or(&"error"));
    }
}
