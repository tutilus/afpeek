//! Lists of rows (records, matches, anomalies, changes), drawn by one renderer that
//! builds the visible lines only.

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::Line,
    widgets::{Block, List, ListState, Paragraph},
};

use crate::view::scroll_indicator;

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

/// What a list shows: `len` rows, a line for each, the selected row if any.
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
}
