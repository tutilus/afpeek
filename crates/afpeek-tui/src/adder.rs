//! The list of what can be added (`+`): records in the list, triplets and groups in
//! the fields. Typing filters it.

use afpeek_core::{
    RecIdx, SfId,
    edit::{Addition, Expected},
    registry::{self, syntax::FieldType},
};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, List, ListState},
};

use crate::list;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Record(SfId),
    Part(Addition),
}

#[derive(Debug, Clone)]
struct Item {
    label: String,
    expected: Expected,
    what: What,
}

#[derive(Debug)]
pub struct Adder {
    /// Record after which to add, or to which.
    pub rec: RecIdx,
    /// Part selected, for triplets and groups.
    pub part: usize,
    title: String,
    items: Vec<Item>,
    filter: String,
    /// Among those the filter keeps.
    selected: usize,
}

/// What a key asks the application for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Add(What, Expected),
}

impl Adder {
    /// `container` is the element records are added in.
    pub fn records(rec: RecIdx, container: Option<SfId>, additions: Vec<(SfId, Expected)>) -> Self {
        let items = additions.into_iter().map(|(id, expected)| {
            let acronym = registry::sf(id).map_or("?", |d| d.acronym);
            Item {
                label: format!("{acronym:<6} {}", registry::display_name(id)),
                expected,
                what: What::Record(id),
            }
        });
        let place = container.map_or("at the top level".to_owned(), |id| {
            let name = registry::display_name(id);
            format!("in: {}", name.strip_prefix("Begin ").unwrap_or(&name))
        });
        Self {
            rec,
            part: 0,
            title: format!(" Add after this record, {place} "),
            items: items.collect(),
            filter: String::new(),
            selected: 0,
        }
    }

    /// `to` names the record.
    pub fn parts(rec: RecIdx, part: usize, to: &str, additions: Vec<(Addition, Expected)>) -> Self {
        let items = additions.into_iter().map(|(addition, expected)| Item {
            label: addition_name(addition),
            expected,
            what: What::Part(addition),
        });
        Self {
            rec,
            part,
            title: format!(" Add to this {to} "),
            items: items.collect(),
            filter: String::new(),
            selected: 0,
        }
    }

    fn shown(&self) -> Vec<&Item> {
        let filter = self.filter.to_lowercase();
        let items = self.items.iter();
        items
            .filter(|i| i.label.to_lowercase().contains(&filter))
            .collect()
    }

    pub fn key(&mut self, code: KeyCode) -> Action {
        match code {
            KeyCode::Esc => return Action::Close,
            KeyCode::Enter => {
                let chosen = self
                    .shown()
                    .get(self.selected)
                    .map(|i| (i.what, i.expected));
                return chosen.map_or(Action::None, |(what, e)| Action::Add(what, e));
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
                let len = self.shown().len();
                if let Some(i) = list::step(code, Some(self.selected), len) {
                    self.selected = i;
                }
            }
        }
        Action::None
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect) {
        let shown = self.shown();
        let mut lines: Vec<Line> = shown
            .iter()
            .map(|item| match item.expected {
                Expected::Missing => Line::from(vec![
                    Span::from(format!(" {} ", item.label)).bold(),
                    Span::from("missing ").fg(Color::Yellow),
                ]),
                Expected::Allowed => Line::from(format!(" {} ", item.label)),
                Expected::Unlisted => {
                    Line::from(format!(" {}  (not listed here) ", item.label)).fg(Color::DarkGray)
                }
            })
            .collect();
        if lines.is_empty() {
            lines.push(Line::from(" Nothing by this name ").fg(Color::Red));
        }
        // Of the same width whatever the filter.
        let widest = self.items.iter().map(|i| i.label.chars().count()).max();
        let width = (widest.unwrap_or(0) as u16 + 22).max(self.title.chars().count() as u16 + 2);
        let height = (self.items.len() as u16 + 2)
            .min(area.height.saturating_sub(2))
            .max(3);
        let [popup] = Layout::horizontal([Constraint::Length(width)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Length(height)])
            .flex(Flex::Center)
            .areas(popup);
        let hint = match self.filter.is_empty() {
            true => " type to filter  Enter: add  Esc: cancel ".to_owned(),
            false => format!(" /{}▏ Enter: add  Esc: cancel ", self.filter),
        };
        let list = List::new(lines)
            .block(
                Block::bordered()
                    .title(self.title.clone())
                    .title_bottom(hint)
                    .border_style(Style::new().fg(Color::Cyan)),
            )
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut state = ListState::default().with_selected(Some(self.selected));
        frame.render_widget(Clear, popup);
        frame.render_stateful_widget(list, popup, &mut state);
    }
}

/// `X'02' Fully Qualified Name: Attribute GID`.
pub fn addition_name(addition: Addition) -> String {
    let Addition::Triplet { id, name } = addition else {
        return "Repeating group".to_owned();
    };
    let triplet = registry::triplet(id).map_or("?", |d| d.name);
    let kinds = registry::triplet_syntax(id).map(|s| s.fields);
    let kind = match kinds.and_then(|f| f.first()).map(|f| &f.ty) {
        Some(FieldType::Code(codes)) if name != 0 => {
            codes.iter().find(|c| c.0 == u32::from(name)).map(|c| c.1)
        }
        _ => None,
    };
    match kind {
        Some(kind) => format!("X'{id:02X}' {triplet}: {kind}"),
        None => format!("X'{id:02X}' {triplet}"),
    }
}
