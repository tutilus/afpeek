//! `afpeek <file.afp>`: lists records and anomalies while the file is indexed
//! in the background. Arrows/j/k to move, n/N for next/previous anomaly, q or Esc to quit.

mod rows;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use afpeek_core::{AfpFile, Envelope, Index, IndexBuilder, Progress, Record, envelope, registry};
use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Gauge, List, ListState},
};
use rows::{Row, Rows, layout_anomalies};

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
        let mut app = App::new(path, data, envelope);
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

struct App<'a> {
    path: String,
    data: &'a [u8],
    envelope: Envelope,
    index: Index,
    rows: Rows,
    progress: Progress,
    /// Selected row.
    selected: usize,
}

impl<'a> App<'a> {
    fn new(path: String, data: &'a [u8], envelope: Envelope) -> Self {
        Self {
            path,
            data,
            envelope,
            index: Index::default(),
            rows: Rows::default(),
            progress: Progress {
                done: 0,
                total: data.len() as u64,
            },
            selected: 0,
        }
    }

    fn run(&mut self, terminal: &mut DefaultTerminal, rx: &mpsc::Receiver<Chunk>) -> Result<()> {
        loop {
            while let Ok(chunk) = rx.try_recv() {
                self.index.append(chunk.index);
                self.rows.update(&self.index);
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
            let last = self.rows.len(&self.index).saturating_sub(1);
            let anomaly = |forward| {
                self.rows
                    .find_anomaly(&self.index, self.data, self.selected, forward)
            };
            let sel = self.selected;
            self.selected = match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Down | KeyCode::Char('j') => sel + 1,
                KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
                KeyCode::PageDown => sel + 20,
                KeyCode::PageUp => sel.saturating_sub(20),
                KeyCode::Home | KeyCode::Char('g') => 0,
                KeyCode::End | KeyCode::Char('G') => last,
                KeyCode::Char('n') => anomaly(true).unwrap_or(sel),
                KeyCode::Char('N') => anomaly(false).unwrap_or(sel),
                _ => sel,
            }
            .min(last);
        }
    }

    fn line(&self, row: usize) -> Line<'static> {
        match self.rows.get(row) {
            Row::Anomaly(k) => {
                let a = &self.index.anomalies[k];
                Line::from(format!("{:>12X}  !! {}", a.offset, a.kind)).fg(Color::Red)
            }
            Row::Record(i) => {
                let mut line = Line::from(record_text(&self.index.records[i]));
                // Layout anomalies are computed for visible rows only.
                for a in layout_anomalies(self.data, &self.index, i) {
                    line.push_span(Span::from(format!("  ! {}", a.kind)).fg(Color::Red));
                }
                line
            }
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
        let end = (start + height).min(self.rows.len(&self.index));
        let items: Vec<Line> = (start..end).map(|row| self.line(row)).collect();
        let title = format!(
            " {} — {} — {} records, {} anomalies — n/N: next/previous anomaly ",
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

fn record_text(r: &Record) -> String {
    let acronym = if r.is_line_data() {
        "LIN"
    } else {
        registry::sf(r.id).map_or("?", |d| d.acronym)
    };
    format!(
        "{:>12X}  {}  {acronym:<6} {:<40}  len={:>5}  flags={:02X}",
        r.offset,
        r.id,
        registry::display_name(r.id),
        r.length,
        r.flags
    )
}
