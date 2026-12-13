//! `afpeek <file.afp>`: lists indexed structured fields.
//! Arrows/j/k to move, `q` or Esc to quit.

use afpeek_core::{AfpFile, Index, registry};
use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    DefaultTerminal,
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, List, ListState},
};

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .context("usage: afpeek <file.afp>")?;
    let file = AfpFile::open(&path).with_context(|| format!("opening {path}"))?;
    let index = Index::build(file.bytes());

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &path, &index);
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal, path: &str, index: &Index) -> Result<()> {
    let mut state = ListState::default().with_selected(Some(0));
    loop {
        terminal.draw(|frame| {
            // Build visible rows only: the index may hold millions of entries.
            let height = frame.area().height.saturating_sub(2) as usize;
            let selected = state.selected().unwrap_or(0);
            let start = selected.saturating_sub(height.saturating_sub(1));
            let items: Vec<Line> = index
                .records
                .iter()
                .skip(start)
                .take(height)
                .map(|e| {
                    let acronym = registry::sf(e.id).map_or("?", |d| d.acronym);
                    Line::from(format!(
                        "{:>12X}  {}  {acronym:<6} {:<40}  len={:>5}  flags={:02X}",
                        e.offset,
                        e.id,
                        registry::display_name(e.id),
                        e.length,
                        e.flags
                    ))
                })
                .collect();
            let title = format!(
                " {path} — {} structured fields, {} anomalies ",
                index.records.len(),
                index.anomalies.len()
            );
            let list = List::new(items)
                .block(Block::bordered().title(title))
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
            let mut view = ListState::default().with_selected(Some(selected - start));
            frame.render_stateful_widget(list, frame.area(), &mut view);
        })?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            let last = index.records.len().saturating_sub(1);
            let sel = state.selected().unwrap_or(0);
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Down | KeyCode::Char('j') => state.select(Some((sel + 1).min(last))),
                KeyCode::Up | KeyCode::Char('k') => state.select(Some(sel.saturating_sub(1))),
                KeyCode::PageDown => state.select(Some((sel + 20).min(last))),
                KeyCode::PageUp => state.select(Some(sel.saturating_sub(20))),
                KeyCode::Home | KeyCode::Char('g') => state.select(Some(0)),
                KeyCode::End | KeyCode::Char('G') => state.select(Some(last)),
                _ => {}
            }
        }
    }
}
