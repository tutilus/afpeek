//! The command palette (Space): every command by its name, with its key.

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, List, ListState},
};

use crate::{list, view::Tab};

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// The same as this key.
    Key(KeyCode),
    /// Shows a tab of the bottom panel.
    Tab(Tab),
}

const fn key(c: char) -> Run {
    Run::Key(KeyCode::Char(c))
}

/// Name, what it does, key shown. The most useful first.
static COMMANDS: &[(&str, Run, &str)] = &[
    ("Search", key('/'), "/"),
    ("Edit the text or the selected field", key('e'), "e"),
    ("Edit the bytes of the record", key('E'), "E"),
    ("Add a record, or a triplet in the fields", key('+'), "+"),
    ("Remove the selected triplet or group", key('-'), "-"),
    ("Delete the record or the element", key('d'), "d"),
    ("Restore the record as in the file", key('U'), "U"),
    ("Undo the last change", key('u'), "u"),
    ("Save the changes to a new file", key('w'), "w"),
    ("Open the file saved", key('o'), "o"),
    ("Extract a page, a resource, text…", key('x'), "x"),
    ("Go to a page", key('p'), "p"),
    ("Go to an offset", key(':'), ":"),
    ("Next match", key('n'), "n"),
    ("Previous match", key('N'), "N"),
    ("Search the type of the selected record", key('*'), "*"),
    ("Next anomaly", key('a'), "a"),
    ("Previous anomaly", key('A'), "A"),
    ("Show the summary", key('1'), "1"),
    ("Show the records", key('2'), "2"),
    ("Show the raw bytes", key('3'), "3"),
    ("Show or hide the tree", key('T'), "T"),
    ("Show or hide the bottom panel", key('i'), "i"),
    ("Show the details", Run::Tab(Tab::Details), "[ ]"),
    ("Show the matches", Run::Tab(Tab::Matches), "m"),
    ("Show the anomalies", Run::Tab(Tab::Anomalies), "[ ]"),
    ("Show the changes", Run::Tab(Tab::Changes), "[ ]"),
    ("Zoom the panel", key('z'), "z"),
    ("Switch the text between EBCDIC and ASCII", key('t'), "t"),
    ("Show or hide the boxes under the bytes", key('b'), "b"),
    ("Show all the keys", key('?'), "?"),
    ("Quit", key('q'), "q"),
];

#[derive(Debug, Default)]
pub struct Palette {
    filter: String,
    /// Among the commands the filter keeps.
    selected: usize,
}

/// What a key asks the application for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Run(Run),
}

impl Palette {
    /// Commands holding every word typed.
    fn shown(&self) -> Vec<&'static (&'static str, Run, &'static str)> {
        let filter = self.filter.to_lowercase();
        let commands = COMMANDS.iter();
        commands
            .filter(|(name, ..)| {
                let name = name.to_lowercase();
                filter.split_whitespace().all(|word| name.contains(word))
            })
            .collect()
    }

    pub fn key(&mut self, code: KeyCode) -> Action {
        match code {
            KeyCode::Esc => return Action::Close,
            KeyCode::Enter => {
                let chosen = self.shown().get(self.selected).map(|c| c.1);
                return chosen.map_or(Action::None, Action::Run);
            }
            KeyCode::Char(c) => {
                self.filter.push(c);
                self.selected = 0;
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.selected = 0;
            }
            code => {
                if let Some(i) = list::step(code, Some(self.selected), self.shown().len()) {
                    self.selected = i;
                }
            }
        }
        Action::None
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect) {
        const NAME: usize = 44;
        let mut lines: Vec<Line> = self
            .shown()
            .iter()
            .map(|(name, _, key)| {
                Line::from(vec![
                    Span::from(format!(" {name:<NAME$}")),
                    Span::from(format!("{key:>4} ")).fg(Color::Cyan),
                ])
            })
            .collect();
        if lines.is_empty() {
            lines.push(Line::from(" No such command ").fg(Color::Red));
        }
        let height = (COMMANDS.len() as u16 + 2)
            .min(area.height.saturating_sub(2))
            .max(3);
        let [popup] = Layout::horizontal([Constraint::Length(NAME as u16 + 8)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Length(height)])
            .flex(Flex::Center)
            .areas(popup);
        let list = List::new(lines)
            .block(
                Block::bordered()
                    .title(format!(" Commands — {}▏", self.filter))
                    .title_bottom(" type a name  Enter: run  Esc: close ")
                    .border_style(Style::new().fg(Color::Cyan)),
            )
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut state = ListState::default().with_selected(Some(self.selected));
        frame.render_widget(Clear, popup);
        frame.render_stateful_widget(list, popup, &mut state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_by_words() {
        let mut palette = Palette::default();
        for c in "tree show".chars() {
            palette.key(KeyCode::Char(c));
        }
        assert_eq!(palette.key(KeyCode::Enter), Action::Run(key('T')));
        for c in "zzz".chars() {
            palette.key(KeyCode::Char(c));
        }
        assert_eq!(palette.key(KeyCode::Enter), Action::None);
        assert_eq!(palette.key(KeyCode::Esc), Action::Close);
    }

    #[test]
    fn keys_are_those_shown() {
        for (name, run, shown) in COMMANDS {
            if let Run::Key(KeyCode::Char(c)) = run {
                assert_eq!(shown.chars().collect::<Vec<_>>(), [*c], "{name}");
            }
            assert!(name.chars().count() <= 44, "{name}");
        }
    }
}
