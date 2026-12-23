//! The look and prompts innatical's command-line tools share.
//!
//! Messages go to stderr and results meant for scripts go to stdout. Colors appear on terminals and in GitHub Actions
//! logs, and never with `NO_COLOR` or when output is piped.
//!
//! Progress, menus and yes or no questions are drawn with [`ratatui`] where [`supported`] says it works, and more plainly
//! elsewhere. It's re-exported for tools that want full-screen views of their own.

mod inline;
mod message;
mod progress;
pub mod prompt;
mod style;
mod table;

pub use anstream::{eprint, eprintln, print, println};
pub use ratatui;

pub use inline::supported;
pub use message::{bullet, done, error, heading, init, next, note, problem, step, warn};
pub use progress::Progress;
pub use style::{Paint, accent, bold, dim, green, red, styles, yellow};
pub use table::Table;
