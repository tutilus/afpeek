//! Editing the value of a field (`e` in the Fields panel), in the way its type
//! calls for: a line of text, a number, a list of codes, flags.

use afpeek_core::{
    EditError, RecIdx,
    edit::{Field, FieldKind, FieldValue},
};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, List, ListState},
};

use crate::{editor::Input, list};

#[derive(Debug)]
pub struct FieldEditor {
    pub rec: RecIdx,
    /// The part changed, as in [`Decoded::flatten`](afpeek_core::Decoded).
    pub part: usize,
    field: Field,
    input: Input,
    /// Code or flag selected, after the typed value for codes.
    selected: usize,
    /// Flags as changed.
    raw: u32,
    pub error: Option<EditError>,
}

/// What a key asks the application for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Set(FieldValue),
}

impl FieldEditor {
    pub fn new(rec: RecIdx, part: usize, field: Field) -> Self {
        let mut raw = 0;
        let mut selected = 0;
        let input = match (&field.value, &field.kind) {
            (FieldValue::Text(text), _) => Input::new(text),
            (FieldValue::Number(n), _) => Input::new(&n.to_string()),
            (&FieldValue::Raw(value), FieldKind::Code { codes, size }) => {
                // On the current code, if it is a documented one.
                selected = codes.iter().position(|c| c.0 == value).map_or(0, |i| i + 1);
                Input::new(&format!("{value:0w$X}", w = 2 * size))
            }
            (&FieldValue::Raw(value), _) => {
                raw = value;
                Input::default()
            }
        };
        Self {
            rec,
            part,
            field,
            input,
            selected,
            raw,
            error: None,
        }
    }

    pub fn key(&mut self, code: KeyCode) -> Action {
        self.error = None;
        match (code, &self.field.kind) {
            (KeyCode::Esc, _) => return Action::Close,
            (KeyCode::Enter, _) => return self.value().map_or(Action::None, Action::Set),
            (_, FieldKind::Text { .. }) => self.input.key(code),
            (KeyCode::Char(c), FieldKind::Number { .. }) => {
                if c.is_ascii_digit() || c == '-' {
                    self.input.key(code);
                }
            }
            (_, FieldKind::Number { .. }) => self.input.key(code),
            (KeyCode::Up | KeyCode::Down, FieldKind::Code { codes, .. }) => {
                self.selected = list::step(code, Some(self.selected), codes.len() + 1).unwrap_or(0);
            }
            (_, FieldKind::Code { .. }) => {
                // Typing goes to the typed value.
                if !matches!(code, KeyCode::Char(c) if !c.is_ascii_hexdigit()) {
                    self.selected = 0;
                    self.input.key(code);
                }
            }
            (
                KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right,
                FieldKind::Bits { bits, size },
            ) => {
                if let Some(bit) = bits.get(self.selected) {
                    let shift = 8 * *size as u32 - u32::from(bit.first + bit.width);
                    let mask = ((1u32 << bit.width) - 1) << shift;
                    let now = (self.raw & mask) >> shift;
                    let next = next_value(bit.values, now, bit.width, code != KeyCode::Left);
                    self.raw = self.raw & !mask | next << shift;
                }
            }
            (_, FieldKind::Bits { bits, .. }) => {
                if let Some(i) = list::step(code, Some(self.selected), bits.len()) {
                    self.selected = i;
                }
            }
        }
        Action::None
    }

    /// The value as changed; `None`, with the reason, if it is not one.
    fn value(&mut self) -> Option<FieldValue> {
        let typed = self.input.text();
        match &self.field.kind {
            FieldKind::Text { .. } => Some(FieldValue::Text(typed)),
            &FieldKind::Number { min, max } => {
                let number = typed.trim().parse().ok().map(FieldValue::Number);
                if number.is_none() {
                    self.error = Some(EditError::OutOfRange { min, max });
                }
                number
            }
            FieldKind::Code { codes, size } => {
                if let Some(code) = self.selected.checked_sub(1).and_then(|i| codes.get(i)) {
                    return Some(FieldValue::Raw(code.0));
                }
                let raw = u32::from_str_radix(typed.trim(), 16).ok();
                if raw.is_none() {
                    let max = (1i128 << (8 * size)) - 1;
                    self.error = Some(EditError::OutOfRange { min: 0, max });
                }
                raw.map(FieldValue::Raw)
            }
            FieldKind::Bits { .. } => Some(FieldValue::Raw(self.raw)),
        }
    }

    fn lines(&self, width: usize) -> Vec<Line<'static>> {
        match &self.field.kind {
            FieldKind::Text { .. } | FieldKind::Number { .. } => vec![self.input.line(width)],
            FieldKind::Code { codes, size } => {
                let typed = match self.selected {
                    0 => {
                        let mut line = Line::from(" X'");
                        line.extend(self.input.line(width.saturating_sub(4)).spans);
                        line.push_span("'");
                        line
                    }
                    _ => Line::from(format!(" X'{}'", self.input.text())).fg(Color::DarkGray),
                };
                let codes = codes.iter().map(|(code, meaning)| {
                    Line::from(format!(" X'{code:0w$X}' {meaning}", w = 2 * size))
                });
                std::iter::once(typed).chain(codes).collect()
            }
            FieldKind::Bits { bits, size } => bits
                .iter()
                .map(|bit| {
                    let shift = 8 * *size as u32 - u32::from(bit.first + bit.width);
                    let value = self.raw >> shift & ((1 << bit.width) - 1);
                    let meaning = bit.values.iter().find(|v| v.0 == value);
                    let meaning = meaning.map_or(String::new(), |v| format!("  {}", v.1));
                    let width = usize::from(bit.width);
                    Line::from(vec![
                        Span::from(format!(" B'{value:0width$b}' {}", bit.name)).bold(),
                        Span::from(meaning),
                    ])
                })
                .collect(),
        }
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect) {
        let inner = usize::from(area.width.saturating_sub(6)).min(90);
        let lines = self.lines(inner);
        let visible = lines
            .len()
            .min(usize::from(area.height.saturating_sub(2)))
            .max(1);
        let width = inner as u16 + 2;
        let height = visible as u16 + 2;
        let [popup] = Layout::horizontal([Constraint::Length(width)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Length(height)])
            .flex(Flex::Center)
            .areas(popup);
        let hint = match (&self.error, &self.field.kind) {
            (Some(error), _) => Line::from(format!(" {error} ")).fg(Color::Red),
            (None, kind) => {
                let allowed = match kind {
                    FieldKind::Text { max, fixed: true } => format!("up to {max} bytes  "),
                    FieldKind::Text { .. } => String::new(),
                    FieldKind::Number { min, max } => format!("{min} to {max}  "),
                    FieldKind::Code { codes: [], .. } => "hex digits  ".to_owned(),
                    FieldKind::Code { .. } => "↑↓ or hex digits  ".to_owned(),
                    FieldKind::Bits { .. } => "Space: next value  ".to_owned(),
                };
                Line::from(format!(" {allowed}Enter: apply  Esc: cancel "))
            }
        };
        let def = self.field.def;
        let block = Block::bordered()
            .title(format!(" {} — {} ", def.name, def.meaning))
            .title_bottom(hint)
            .border_style(Style::new().fg(Color::Cyan));
        // A line being typed shows its own cursor.
        let typing = match self.field.kind {
            FieldKind::Text { .. } | FieldKind::Number { .. } => true,
            FieldKind::Code { .. } => self.selected == 0,
            FieldKind::Bits { .. } => false,
        };
        let mut list = List::new(lines).block(block);
        if !typing {
            list = list.highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        }
        let mut state = ListState::default().with_selected(Some(self.selected));
        frame.render_widget(Clear, popup);
        frame.render_stateful_widget(list, popup, &mut state);
    }
}

/// The documented value after `now`, or before it; with none or one documented, the
/// next number.
fn next_value(values: &[(u32, &str)], now: u32, width: u8, forward: bool) -> u32 {
    let step = |i: usize, n: usize| (i + if forward { 1 } else { n - 1 }) % n;
    if width == 1 || values.len() < 2 {
        let n = 1usize << width;
        return step(now as usize, n) as u32;
    }
    match values.iter().position(|v| v.0 == now) {
        Some(i) => values[step(i, values.len())].0,
        None => values[0].0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_cycle() {
        let one = &[(1, "set")];
        assert_eq!(next_value(one, 0, 1, true), 1);
        assert_eq!(next_value(one, 1, 1, true), 0);
        let some = &[(0b01, "a"), (0b10, "b"), (0b11, "c")];
        assert_eq!(next_value(some, 0b11, 2, true), 0b01);
        assert_eq!(next_value(some, 0b01, 2, false), 0b11);
        assert_eq!(next_value(some, 0b00, 2, true), 0b01);
        assert_eq!(next_value(&[], 3, 2, true), 0);
    }
}
