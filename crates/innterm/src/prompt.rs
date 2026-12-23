//! Questions on the terminal. They all fail instead of waiting when nobody is there to answer.

use std::io::{BufRead, IsTerminal, Write, stderr, stdin};

use anyhow::{Context, Result, bail};
use ratatui::{
    Frame,
    crossterm::{
        event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
        terminal::{disable_raw_mode, enable_raw_mode},
    },
    layout::{Constraint, Layout},
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{List, ListItem, ListState},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    accent, bold, dim, done, eprint, eprintln,
    inline::Inline,
    style::{accent_ratatui, plain_text},
    yellow,
};

const VISIBLE: usize = 10;

/// Whether someone can answer questions.
pub fn interactive() -> bool {
    stdin().is_terminal() && stderr().is_terminal()
}

fn ensure_interactive(question: &str) -> Result<()> {
    if !interactive() {
        bail!("this needs an answer, but there's no terminal to ask on: {question}");
    }
    Ok(())
}

/// Asks a yes or no question. Enter picks `default`.
pub fn confirm(question: &str, default: bool) -> Result<bool> {
    ensure_interactive(question)?;
    if let Some(mut inline) = Inline::open(1) {
        let mut yes = default;
        let title = plain_text(question);
        let finished = pick(&mut inline, &mut yes, press_confirm, |yes, frame| draw_confirm(*yes, &title, frame));
        drop(inline);
        finished?;
        done(format!("{} {}", bold(question), accent(if yes { "yes" } else { "no" })));
        return Ok(yes);
    }
    loop {
        eprint!("{} {} ", bold(question), dim(if default { "[Y/n]" } else { "[y/N]" }));
        match read_line()?.to_lowercase().as_str() {
            "" => return Ok(default),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => eprintln!("{}", yellow("Answer y or n.")),
        }
    }
}

/// Asks for a line of text. Enter picks `default`, if there is one.
pub fn ask(question: &str, default: Option<&str>) -> Result<String> {
    ensure_interactive(question)?;
    loop {
        eprint!("{} ", bold(question));
        if let Some(default) = default.filter(|default| !default.is_empty()) {
            eprint!("{} ", dim(format!("[{default}]")));
        }
        let answer = read_line()?;
        match default {
            _ if !answer.is_empty() => return Ok(answer),
            Some(default) => return Ok(default.to_owned()),
            None => eprintln!("{}", yellow("This one needs an answer.")),
        }
    }
}

/// Asks for a secret without showing it.
pub fn hidden(question: &str) -> Result<String> {
    ensure_interactive(question)?;
    eprint!("{} ", bold(question));
    stderr().flush()?;
    rpassword::read_password().context("couldn't read from the terminal")
}

/// Asks for one of `options`, each a name and what it means, and gives its index.
pub fn choose(question: &str, options: &[(&str, &str)]) -> Result<usize> {
    ensure_interactive(question)?;
    Ok(pick_from(question, options, false)?[0])
}

/// Asks for any number of `options`, and gives their indexes.
pub fn choose_many(question: &str, options: &[(&str, &str)]) -> Result<Vec<usize>> {
    ensure_interactive(question)?;
    pick_from(question, options, true)
}

fn pick_from(question: &str, options: &[(&str, &str)], many: bool) -> Result<Vec<usize>> {
    let title = plain_text(question);
    let mut menu = Menu::new(&title, options, many);
    let Some(mut inline) = Inline::open(menu.height()) else {
        return numbered(question, options, many);
    };
    let finished = pick(&mut inline, &mut menu, Menu::press, Menu::draw);
    drop(inline);
    finished?;
    let answer = menu.answer();
    let names: Vec<&str> = answer.iter().map(|index| options[*index].0).collect();
    let names = if names.is_empty() { "none".into() } else { names.join(", ") };
    done(format!("{} {}", bold(question), accent(names)));
    Ok(answer)
}

fn read_line() -> Result<String> {
    stderr().flush().ok();
    let mut line = String::new();
    if stdin().lock().read_line(&mut line).context("couldn't read from the terminal")? == 0 {
        bail!("cancelled");
    }
    Ok(line.trim().to_owned())
}

fn numbered(question: &str, options: &[(&str, &str)], many: bool) -> Result<Vec<usize>> {
    eprintln!("{}", bold(question));
    for (number, (name, about)) in options.iter().enumerate() {
        eprintln!("  {} {name}  {}", accent(format!("{}.", number + 1)), dim(about));
    }
    let hint = if many { "Numbers, separated by spaces:" } else { "Number:" };
    loop {
        eprint!("{} ", bold(hint));
        let answer = read_line()?;
        let picked: Option<Vec<usize>> = answer
            .split([' ', ','])
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<usize>().ok()?.checked_sub(1).filter(|index| *index < options.len()))
            .collect();
        match picked {
            Some(picked) if many || picked.len() == 1 => return Ok(picked),
            _ => eprintln!("{}", yellow("Pick from the numbers in the list.")),
        }
    }
}

enum Step {
    Stay,
    Finish,
    Cancel,
}

struct Menu<'a> {
    question: &'a str,
    options: &'a [(&'a str, &'a str)],
    state: ListState,
    /// Which options are ticked, when more than one can be.
    ticked: Option<Vec<bool>>,
}

impl<'a> Menu<'a> {
    fn new(question: &'a str, options: &'a [(&'a str, &'a str)], many: bool) -> Self {
        assert!(!options.is_empty(), "a menu needs options");
        Self {
            question,
            options,
            state: ListState::default().with_selected(Some(0)),
            ticked: many.then(|| vec![false; options.len()]),
        }
    }

    fn at(&self) -> usize {
        self.state.selected().unwrap_or(0)
    }

    fn answer(&self) -> Vec<usize> {
        match &self.ticked {
            Some(ticked) => (0..ticked.len()).filter(|index| ticked[*index]).collect(),
            None => vec![self.at()],
        }
    }

    fn height(&self) -> u16 {
        self.options.len().min(VISIBLE) as u16 + 2
    }

    fn press(&mut self, key: KeyEvent) -> Step {
        let count = self.options.len();
        match key.code {
            _ if cancels(key) => return Step::Cancel,
            KeyCode::Char('q') => return Step::Cancel,
            KeyCode::Enter => return Step::Finish,
            KeyCode::Up | KeyCode::Char('k') => self.state.select(Some((self.at() + count - 1) % count)),
            KeyCode::Down | KeyCode::Char('j') => self.state.select(Some((self.at() + 1) % count)),
            KeyCode::Char(' ') => {
                let at = self.at();
                if let Some(ticked) = &mut self.ticked {
                    ticked[at] = !ticked[at];
                }
            }
            _ => {}
        }
        Step::Stay
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [title, list, keys] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)]).areas(frame.area());
        let accent = Style::new().fg(accent_ratatui());
        let names = self.options.iter().map(|(name, _)| name.width()).max().unwrap_or(0);
        let items = self.options.iter().enumerate().map(|(index, (name, about))| {
            let here = index == self.at();
            let mut spans = vec![Span::styled(if here { "❯ " } else { "  " }, accent)];
            if let Some(ticked) = &self.ticked {
                spans.push(match ticked[index] {
                    true => Span::styled("◉ ", accent),
                    false => "○ ".dim(),
                });
            }
            let name = format!("{name}{}", " ".repeat(names - name.width() + 2));
            spans.push(if here { Span::styled(name, accent.bold()) } else { name.into() });
            spans.push(about.dim());
            ListItem::new(Line::from(spans))
        });
        let help = match self.ticked {
            Some(_) => "↑↓ move  space select  enter confirm  esc cancel",
            None => "↑↓ move  enter choose  esc cancel",
        };
        frame.render_widget(self.question.bold(), title);
        frame.render_stateful_widget(List::new(items), list, &mut self.state);
        frame.render_widget(help.dim(), keys);
    }
}

struct RawMode;

impl RawMode {
    fn enable() -> Result<Self> {
        enable_raw_mode().context("couldn't read keys from the terminal")?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

/// Draws `state` and gives it keys until it's finished. Fails if it's cancelled.
fn pick<T>(inline: &mut Inline, state: &mut T, press: impl Fn(&mut T, KeyEvent) -> Step, draw: impl Fn(&mut T, &mut Frame)) -> Result<()> {
    let _raw = RawMode::enable()?;
    loop {
        inline.draw(|frame| draw(state, frame))?;
        if let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
        {
            match press(state, key) {
                Step::Stay => {}
                Step::Finish => return Ok(()),
                Step::Cancel => bail!("cancelled"),
            }
        }
    }
}

fn cancels(key: KeyEvent) -> bool {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    key.code == KeyCode::Esc || (control && matches!(key.code, KeyCode::Char('c' | 'd')))
}

/// Y and N only move, so the Enter people type after them doesn't answer the next question.
fn press_confirm(yes: &mut bool, key: KeyEvent) -> Step {
    match key.code {
        _ if cancels(key) => return Step::Cancel,
        KeyCode::Enter => return Step::Finish,
        KeyCode::Char('y' | 'Y') => *yes = true,
        KeyCode::Char('n' | 'N') => *yes = false,
        KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::Char(' ' | 'h' | 'l') => *yes = !*yes,
        _ => {}
    }
    Step::Stay
}

fn draw_confirm(yes: bool, question: &str, frame: &mut Frame) {
    let option = |name, picked| match picked {
        true => Span::styled(format!("❯ {name}"), Style::new().fg(accent_ratatui()).bold()),
        false => format!("  {name}").dim(),
    };
    let line = Line::from(vec![
        question.bold(),
        "  ".into(),
        option("Yes", yes),
        "  ".into(),
        option("No", !yes),
        "   ←→ move  enter confirm".dim(),
    ]);
    frame.render_widget(line, frame.area());
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;

    const OPTIONS: &[(&str, &str)] = &[("os", "Servers"), ("ship", "Releases"), ("id", "Accounts")];

    fn press(menu: &mut Menu, codes: &[KeyCode]) {
        for code in codes {
            assert!(matches!(menu.press((*code).into()), Step::Stay));
        }
    }

    fn screen(menu: &mut Menu) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(50, menu.height())).unwrap();
        terminal.draw(|frame| menu.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn picks_one_and_wraps_around() {
        let mut menu = Menu::new("Which?", OPTIONS, false);
        assert_eq!(menu.answer(), [0]);
        press(&mut menu, &[KeyCode::Up]);
        assert_eq!(menu.answer(), [2]);
        press(&mut menu, &[KeyCode::Down, KeyCode::Down]);
        assert_eq!(menu.answer(), [1]);
        assert_eq!(
            screen(&mut menu),
            [
                "Which?",
                "  os    Servers",
                "❯ ship  Releases",
                "  id    Accounts",
                "↑↓ move  enter choose  esc cancel"
            ]
        );
    }

    #[test]
    fn picks_several() {
        let mut menu = Menu::new("Which?", OPTIONS, true);
        assert!(menu.answer().is_empty());
        press(
            &mut menu,
            &[
                KeyCode::Char(' '),
                KeyCode::Down,
                KeyCode::Char(' '),
                KeyCode::Char(' '),
                KeyCode::Down,
                KeyCode::Char(' '),
            ],
        );
        assert_eq!(menu.answer(), [0, 2]);
        assert_eq!(
            screen(&mut menu)[1..4],
            ["  ◉ os    Servers", "  ○ ship  Releases", "❯ ◉ id    Accounts"]
        );
    }

    #[test]
    fn long_menus_scroll() {
        let options = vec![("option", ""); 30];
        let mut menu = Menu::new("Which?", &options, false);
        press(&mut menu, &[KeyCode::Up]);
        let screen = screen(&mut menu);
        assert_eq!(screen.len(), VISIBLE + 2);
        assert!(screen[VISIBLE].starts_with('❯'));
    }

    #[test]
    fn confirms() {
        let mut yes = false;
        for (code, expected) in [(KeyCode::Char('y'), true), (KeyCode::Char('n'), false), (KeyCode::Left, true)] {
            assert!(matches!(press_confirm(&mut yes, code.into()), Step::Stay));
            assert_eq!(yes, expected);
        }
        assert!(matches!(press_confirm(&mut yes, KeyCode::Enter.into()), Step::Finish));
        assert!(matches!(press_confirm(&mut yes, KeyCode::Esc.into()), Step::Cancel));
    }

    #[test]
    fn control_c_cancels() {
        let mut menu = Menu::new("Which?", OPTIONS, false);
        assert!(matches!(
            menu.press(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Step::Cancel
        ));
    }
}
