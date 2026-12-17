//! The text editor (`e`): the pieces of text of a PTX, one per line, changed one
//! at a time.

use afpeek_core::{EditError, RecIdx, edit::Fragment};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, List, ListState},
};

use crate::list;

/// A line of text being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    chars: Vec<char>,
    cursor: usize,
}

impl Input {
    pub fn new(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let cursor = chars.len();
        Self { chars, cursor }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char(c) => {
                self.chars.insert(self.cursor, c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            _ => {}
        }
    }

    /// The part around the cursor fitting in `width`, the cursor inverted.
    pub fn line(&self, width: usize) -> Line<'static> {
        let start = (self.cursor + 1).saturating_sub(width.max(1));
        let shown = |range: &[char]| range.iter().map(|&c| printable(c)).collect::<String>();
        let end = (start + width).min(self.chars.len());
        let at = self.chars.get(self.cursor).copied().unwrap_or(' ');
        let after = (self.cursor + 1).min(end.max(self.cursor));
        Line::from(vec![
            Span::from(shown(&self.chars[start..self.cursor])),
            Span::from(printable(at).to_string()).add_modifier(Modifier::REVERSED),
            Span::from(shown(self.chars.get(after..end).unwrap_or_default())),
        ])
        .bold()
    }
}

fn printable(c: char) -> char {
    if c.is_control() { '·' } else { c }
}

#[derive(Debug)]
pub struct Editor {
    pub rec: RecIdx,
    pub fragments: Vec<Fragment>,
    pub selected: usize,
    /// The selected text, being changed.
    pub input: Option<Input>,
    pub error: Option<EditError>,
}

/// What a key asks the application for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Undo,
    /// Replace the text of the selected fragment.
    Set(String),
}

impl Editor {
    /// Starts on the fragment at `cursor`, an offset in the record, or the next one.
    pub fn new(rec: RecIdx, fragments: Vec<Fragment>, cursor: u64) -> Self {
        let last = fragments.len().saturating_sub(1);
        let selected = fragments
            .partition_point(|f| f.range.end <= cursor)
            .min(last);
        Self {
            rec,
            fragments,
            selected,
            input: None,
            error: None,
        }
    }

    pub fn key(&mut self, code: KeyCode) -> Action {
        self.error = None;
        if let Some(input) = &mut self.input {
            match code {
                KeyCode::Enter => return Action::Set(input.text()),
                KeyCode::Esc => self.input = None,
                code => input.key(code),
            }
            return Action::None;
        }
        match code {
            KeyCode::Esc | KeyCode::Char('q') => return Action::Close,
            KeyCode::Char('u') => return Action::Undo,
            KeyCode::Enter | KeyCode::Char('e') => {
                let Some(fragment) = self.fragments.get(self.selected) else {
                    return Action::None;
                };
                match &fragment.limit {
                    // Text of the same length may do.
                    None | Some(EditError::Complex) => {
                        self.input = Some(Input::new(&fragment.text));
                    }
                    Some(limit) => self.error = Some(limit.clone()),
                }
            }
            code => {
                let len = self.fragments.len();
                if let Some(i) = list::step(code, Some(self.selected), len) {
                    self.selected = i;
                }
            }
        }
        Action::None
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, title: String) {
        let height = (self.fragments.len() as u16 + 2).clamp(5, area.height.max(5));
        let popup = Rect {
            height: height.min(area.height),
            ..area
        };
        let width = usize::from(popup.width.saturating_sub(2));
        let visible = usize::from(popup.height.saturating_sub(2)).max(1);
        // The selection in the middle, what surrounds it in sight.
        let last = self.fragments.len().saturating_sub(visible);
        let top = self.selected.saturating_sub(visible / 2).min(last);
        let lines = self.fragments.iter().enumerate().skip(top).take(visible);
        let lines: Vec<Line> = lines
            .map(|(i, f)| match &self.input {
                Some(input) if i == self.selected => input.line(width),
                _ => {
                    let text: String = f.text.chars().map(printable).collect();
                    let line = Line::from(text);
                    match f.limit {
                        Some(_) => line.fg(Color::DarkGray),
                        None => line,
                    }
                }
            })
            .collect();
        let hint = match (&self.error, &self.input) {
            (Some(error), _) => Line::from(format!(" {error} ")).fg(Color::Red),
            (None, Some(_)) => Line::from(" Enter: apply  Esc: cancel "),
            (None, None) => Line::from(" Enter: change  u: undo  Esc: close "),
        };
        let block = Block::bordered()
            .title(title)
            .title_bottom(hint)
            .border_style(Style::new().fg(Color::Cyan));
        let mut list = List::new(lines).block(block);
        if self.input.is_none() {
            list = list.highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        }
        let mut state = ListState::default().with_selected(Some(self.selected - top));
        frame.render_widget(Clear, popup);
        frame.render_stateful_widget(list, popup, &mut state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_at_the_cursor() {
        let mut input = Input::new("Total");
        for code in [
            KeyCode::Home,
            KeyCode::Delete,
            KeyCode::Char('é'),
            KeyCode::Right,
            KeyCode::Backspace,
            KeyCode::End,
            KeyCode::Right,
            KeyCode::Char('!'),
        ] {
            input.key(code);
        }
        assert_eq!(input.text(), "étal!");
        for _ in 0..9 {
            input.key(KeyCode::Backspace);
        }
        assert_eq!(input.text(), "");
    }

    #[test]
    fn long_lines_scroll_with_the_cursor() {
        let mut input = Input::new("0123456789");
        assert_eq!(input.line(5).to_string(), "6789 ");
        input.key(KeyCode::Home);
        assert_eq!(input.line(5).to_string(), "01234");
        assert_eq!(Input::new("").line(5).to_string(), " ");
        assert_eq!(Input::new("abc").line(5).to_string(), "abc ");
    }
}
