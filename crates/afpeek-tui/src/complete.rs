//! Completion of `sf:` searches: the types the input may be, those in the file
//! first, so that nobody has to remember acronyms.

use afpeek_core::{Counts, SfId, registry};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, List, ListState},
};

/// Candidates shown at once.
const ROWS: usize = 8;

/// What follows `sf:` in a search, if it is one.
pub fn stem(input: &str) -> Option<&str> {
    input.strip_prefix("sf:")
}

/// Types `stem` may be, those in the file first.
pub fn candidates(stem: &str, records: &Counts<SfId>) -> Vec<SfId> {
    let mut found: Vec<_> = registry::complete_sf(stem).iter().map(|d| d.id).collect();
    found.sort_by_key(|&id| records.get(id) == 0);
    found
}

/// Candidates gone through with Tab: fixed while the input shows one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub items: Vec<SfId>,
    pub selected: usize,
}

impl Completion {
    /// Starts on the first candidate, or the last one backwards.
    pub fn new(items: Vec<SfId>, forward: bool) -> Option<Self> {
        let last = items.len().checked_sub(1)?;
        let selected = if forward { 0 } else { last };
        Some(Self { items, selected })
    }

    /// To the next candidate, or the previous one, wrapping.
    pub fn step(&mut self, forward: bool) {
        let n = self.items.len();
        self.selected = (self.selected + if forward { 1 } else { n - 1 }) % n;
    }

    pub fn current(&self) -> SfId {
        self.items[self.selected]
    }
}

/// Draws the candidates at the bottom left of `area`, with how many records of
/// the file are of each type.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    items: &[SfId],
    selected: Option<usize>,
    records: &Counts<SfId>,
) {
    let top = selected.map_or(0, |s| s.saturating_sub(ROWS - 1));
    let mut lines: Vec<Line> = items
        .iter()
        .skip(top)
        .take(ROWS)
        .map(|&id| {
            let acronym = registry::sf(id).map_or("?", |d| d.acronym);
            let name = registry::display_name(id);
            let count = records.get(id);
            let line = Line::from(vec![
                Span::from(format!(" {acronym:<6}")).bold(),
                Span::from(format!("{name:<42}{count:>8} ")),
            ]);
            if count == 0 {
                line.fg(Color::DarkGray)
            } else {
                line
            }
        })
        .collect();
    let title = if items.is_empty() {
        lines.push(Line::from(" No such type: acronym, name or hex ID ").fg(Color::Red));
        " Types ".to_owned()
    } else {
        format!(" {} types — Tab: next ", items.len())
    };
    let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
    let height = (lines.len() as u16 + 2).min(area.height);
    let popup = Rect {
        x: area.x,
        y: area.bottom() - height,
        width: width.min(area.width),
        height,
    };
    let list = List::new(lines)
        .block(
            Block::bordered()
                .title(title)
                .border_style(Style::new().fg(Color::Cyan)),
        )
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut state = ListState::default().with_selected(selected.map(|s| s - top));
    frame.render_widget(Clear, popup);
    frame.render_stateful_widget(list, popup, &mut state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_in_the_file_come_first() {
        let id = |acronym| registry::sf_by_acronym(acronym).unwrap().id;
        let mut records = Counts::default();
        records.add(id("BPT"), 3);
        let found = candidates("BP", &records);
        assert_eq!(found[0], id("BPT"));
        assert!(found.contains(&id("BPG")));
        assert_eq!(stem("sf:BP"), Some("BP"));
        assert_eq!(stem("BP"), None);
    }

    #[test]
    fn steps_wrap() {
        let items = candidates("BP", &Counts::default());
        let mut c = Completion::new(items.clone(), true).unwrap();
        assert_eq!(c.current(), items[0]);
        c.step(false);
        assert_eq!(c.current(), *items.last().unwrap());
        c.step(true);
        assert_eq!(c.selected, 0);
        assert_eq!(Completion::new(Vec::new(), true), None);
    }
}
