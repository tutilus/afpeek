//! `afpeek <file.afp>`: lists records while the file is indexed in the background.
//! Arrows/j/k to move, `q` or Esc to quit.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use afpeek_core::{AfpFile, Envelope, Index, IndexBuilder, Progress, envelope, registry};
use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Gauge, List, ListState},
};

/// Bytes indexed between two updates sent to the UI.
const CHUNK_BYTES: usize = 16 << 20;

struct Chunk {
    index: Index,
    progress: Progress,
}

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .context("usage: afpeek <file.afp>")?;
    let file = AfpFile::open(&path).with_context(|| format!("opening {path}"))?;
    let data = file.bytes();
    let envelope = envelope::detect(data);
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();

    let mut terminal = ratatui::init();
    let result = thread::scope(|s| {
        let stop = &stop;
        s.spawn(move || index_in_background(data, envelope, tx, stop));
        let mut app = App::new(path, envelope, data.len() as u64);
        let result = app.run(&mut terminal, &rx);
        stop.store(true, Ordering::Relaxed);
        result
    });
    ratatui::restore();
    result
}

fn index_in_background(
    data: &[u8],
    envelope: Envelope,
    tx: mpsc::Sender<Chunk>,
    stop: &AtomicBool,
) {
    let mut builder = IndexBuilder::new(data, envelope);
    while !stop.load(Ordering::Relaxed) {
        let mut index = Index::default();
        let progress = builder.advance(CHUNK_BYTES, &mut index);
        if tx.send(Chunk { index, progress }).is_err() || progress.is_complete() {
            break;
        }
    }
}

struct App {
    path: String,
    envelope: Envelope,
    index: Index,
    progress: Progress,
    selected: usize,
}

impl App {
    fn new(path: String, envelope: Envelope, total: u64) -> Self {
        Self {
            path,
            envelope,
            index: Index::default(),
            progress: Progress { done: 0, total },
            selected: 0,
        }
    }

    fn run(&mut self, terminal: &mut DefaultTerminal, rx: &mpsc::Receiver<Chunk>) -> Result<()> {
        loop {
            while let Ok(chunk) = rx.try_recv() {
                self.index.append(chunk.index);
                self.progress = chunk.progress;
            }
            terminal.draw(|frame| self.draw(frame))?;

            // Poll often while indexing, to refresh the list and the gauge.
            let ms = if self.progress.is_complete() {
                1000
            } else {
                50
            };
            if !event::poll(Duration::from_millis(ms))? {
                continue;
            }
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            let last = self.index.records.len().saturating_sub(1);
            let sel = self.selected;
            self.selected = match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Down | KeyCode::Char('j') => sel + 1,
                KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
                KeyCode::PageDown => sel + 20,
                KeyCode::PageUp => sel.saturating_sub(20),
                KeyCode::Home | KeyCode::Char('g') => 0,
                KeyCode::End | KeyCode::Char('G') => last,
                _ => sel,
            }
            .min(last);
        }
    }

    fn draw(&self, frame: &mut Frame) {
        let indexing = !self.progress.is_complete();
        let [list_area, gauge_area] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(u16::from(indexing))])
                .areas(frame.area());

        // Build visible rows only: the index may hold millions of entries.
        let height = list_area.height.saturating_sub(2) as usize;
        let start = self.selected.saturating_sub(height.saturating_sub(1));
        let items: Vec<Line> = self.index.records[start..]
            .iter()
            .take(height)
            .map(|r| {
                let acronym = if r.is_line_data() {
                    "LIN"
                } else {
                    registry::sf(r.id).map_or("?", |d| d.acronym)
                };
                Line::from(format!(
                    "{:>12X}  {}  {acronym:<6} {:<40}  len={:>5}  flags={:02X}",
                    r.offset,
                    r.id,
                    registry::display_name(r.id),
                    r.length,
                    r.flags
                ))
            })
            .collect();
        let title = format!(
            " {} — {} — {} records, {} anomalies ",
            self.path,
            self.envelope.name(),
            self.index.records.len(),
            self.index.anomalies.len()
        );
        let list = List::new(items)
            .block(Block::bordered().title(title))
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut view = ListState::default().with_selected(Some(self.selected - start));
        frame.render_stateful_widget(list, list_area, &mut view);

        if indexing {
            let ratio = self.progress.ratio();
            let gauge = Gauge::default()
                .ratio(ratio)
                .label(format!("Indexing {:.0}%", ratio * 100.0));
            frame.render_widget(gauge, gauge_area);
        }
    }
}
