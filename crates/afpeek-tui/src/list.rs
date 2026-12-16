//! The List panel: tabs over the records, the search matches and the index
//! anomalies, drawn by one renderer that builds the visible lines only.

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, List, ListState, Paragraph},
};

use crate::view::scroll_indicator;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListTab {
    #[default]
    Records,
    Matches,
    Anomalies,
}

impl ListTab {
    pub const ALL: [ListTab; 3] = [ListTab::Records, ListTab::Matches, ListTab::Anomalies];

    pub fn name(self) -> &'static str {
        match self {
            ListTab::Records => "Records",
            ListTab::Matches => "Matches",
            ListTab::Anomalies => "Anomalies",
        }
    }

    /// The next tab, or the previous one, wrapping.
    pub fn next(self, forward: bool) -> ListTab {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        let step = if forward { 1 } else { Self::ALL.len() - 1 };
        Self::ALL[(i + step) % Self::ALL.len()]
    }
}

/// Rows moved by PageUp and PageDown.
const PAGE: usize = 20;

/// Row selected after a movement key among `len` rows, from `selected` (none
/// yet: the first). `None` when `code` does not move or there are no rows.
pub fn step(code: KeyCode, selected: Option<usize>, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let Some(sel) = selected else {
        return matches!(
            code,
            KeyCode::Down
                | KeyCode::Char('j')
                | KeyCode::PageDown
                | KeyCode::Home
                | KeyCode::Char('g')
        )
        .then_some(0)
        .or_else(|| matches!(code, KeyCode::End | KeyCode::Char('G')).then_some(last));
    };
    let next = match code {
        KeyCode::Down | KeyCode::Char('j') => sel + 1,
        KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
        KeyCode::PageDown => sel + PAGE,
        KeyCode::PageUp => sel.saturating_sub(PAGE),
        KeyCode::Home | KeyCode::Char('g') => 0,
        KeyCode::End | KeyCode::Char('G') => last,
        _ => return None,
    };
    Some(next.min(last))
}

/// The tabs with their counts, the current one highlighted; only the current
/// one, with its position, when they do not fit in `width`.
pub fn title(current: ListTab, counts: [String; 3], width: u16) -> Line<'static> {
    let label = |tab: ListTab, count: &str| format!(" {} {count} ", tab.name());
    let mut line = Line::default();
    for (i, (tab, count)) in ListTab::ALL.into_iter().zip(&counts).enumerate() {
        if i > 0 {
            line.push_span(Span::from("│").fg(Color::DarkGray));
        }
        let span = Span::from(label(tab, count));
        line.push_span(if tab == current {
            span.bold()
        } else {
            span.fg(Color::DarkGray)
        });
    }
    if line.width() + 2 <= usize::from(width) {
        return line;
    }
    let i = ListTab::ALL.iter().position(|&t| t == current).unwrap_or(0);
    Line::from(vec![
        Span::from(label(current, &counts[i])).bold(),
        Span::from(format!("{}/3 ", i + 1)).fg(Color::DarkGray),
    ])
}

/// What a tab shows: `len` rows, a line for each, the selected row if any.
pub struct Rows<F> {
    pub len: usize,
    pub selected: Option<usize>,
    pub line: F,
    /// Above the rows, such as counts.
    pub header: Option<Line<'static>>,
    /// Shown when there are no rows.
    pub empty: &'static str,
}

/// Draws the rows from `top`, scrolled just enough to show the selection and
/// without empty lines at the end; returns the new `top`.
pub fn draw<F>(frame: &mut Frame, area: Rect, block: Block, top: usize, rows: Rows<F>) -> usize
where
    F: Fn(usize) -> Line<'static>,
{
    let inner = block.inner(area);
    let [header, body] = Layout::vertical([
        Constraint::Length(u16::from(rows.header.is_some())),
        Constraint::Min(0),
    ])
    .areas(inner);
    let height = usize::from(body.height).max(1);
    let mut top = top.min(rows.len.saturating_sub(height));
    if let Some(sel) = rows.selected {
        top = top.clamp(sel.saturating_sub(height - 1), sel);
    }
    frame.render_widget(scroll_indicator(block, top, height, rows.len), area);
    if let Some(line) = rows.header {
        frame.render_widget(line.fg(Color::DarkGray), header);
    }
    if rows.len == 0 {
        frame.render_widget(Paragraph::new(rows.empty).fg(Color::DarkGray), body);
        return 0;
    }
    let end = (top + height).min(rows.len);
    let items: Vec<Line> = (top..end).map(&rows.line).collect();
    let list = List::new(items).highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let selected = rows
        .selected
        .filter(|s| (top..end).contains(s))
        .map(|s| s - top);
    frame.render_stateful_widget(
        list,
        body,
        &mut ListState::default().with_selected(selected),
    );
    top
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_wrap() {
        assert_eq!(ListTab::Records.next(true), ListTab::Matches);
        assert_eq!(ListTab::Anomalies.next(true), ListTab::Records);
        assert_eq!(ListTab::Records.next(false), ListTab::Anomalies);
    }

    #[test]
    fn steps_stay_in_bounds() {
        assert_eq!(step(KeyCode::Down, Some(4), 5), Some(4));
        assert_eq!(step(KeyCode::PageUp, Some(4), 5), Some(0));
        assert_eq!(step(KeyCode::Char('G'), Some(0), 5), Some(4));
        assert_eq!(step(KeyCode::Down, None, 5), Some(0));
        assert_eq!(step(KeyCode::End, None, 5), Some(4));
        assert_eq!(step(KeyCode::Up, None, 5), None);
        assert_eq!(step(KeyCode::Down, Some(0), 0), None);
        assert_eq!(step(KeyCode::Char('x'), Some(0), 5), None);
    }

    #[test]
    fn title_shows_the_current_tab_when_narrow() {
        let counts = || ["205".to_owned(), "3".to_owned(), "0".to_owned()];
        let wide = title(ListTab::Matches, counts(), 80).to_string();
        assert_eq!(wide, " Records 205 │ Matches 3 │ Anomalies 0 ");
        let narrow = title(ListTab::Matches, counts(), 24).to_string();
        assert_eq!(narrow, " Matches 3 2/3 ");
    }
}
