//! `afpeek <file.afp>`: the tree and the records, with anomalies, while the file
//! is indexed in the background. Keys are listed in [`HELP`].

mod rows;
mod tree_view;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use afpeek_core::{
    AfpFile, CodePage, Envelope, Index, IndexBuilder, NodeId, Progress, Record, Tree, ebcdic,
    envelope, registry,
};
use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Gauge, List, ListState},
};
use rows::{Row, Rows, layout_anomalies};
use tree_view::TreeView;

const HELP: &str = "Tab: tree/records  ←→ Space: fold  n/N: anomaly  p: page  q: quit";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Tree,
    Records,
}

struct App<'a> {
    path: String,
    data: &'a [u8],
    envelope: Envelope,
    cp: CodePage,
    index: Index,
    rows: Rows,
    progress: Progress,
    focus: Focus,
    /// Selected row of the record list.
    selected: usize,
    /// First row shown in the record list.
    top: usize,
    tree_view: TreeView,
    /// Page number being typed after `p`.
    prompt: Option<String>,
    message: Option<String>,
}

impl<'a> App<'a> {
    fn new(path: String, data: &'a [u8], envelope: Envelope) -> Self {
        Self {
            path,
            data,
            envelope,
            cp: CodePage::default(),
            index: Index::default(),
            rows: Rows::default(),
            progress: Progress {
                done: 0,
                total: data.len() as u64,
            },
            focus: Focus::Records,
            selected: 0,
            top: 0,
            tree_view: TreeView::default(),
            prompt: None,
            message: None,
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
            self.message = None;
            if self.prompt.is_some() {
                self.prompt_key(key.code);
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Tab | KeyCode::BackTab => {
                    self.focus = match self.focus {
                        Focus::Tree => Focus::Records,
                        Focus::Records => Focus::Tree,
                    };
                }
                KeyCode::Char('p') => self.prompt = Some(String::new()),
                code => match self.focus {
                    Focus::Records => self.records_key(code),
                    Focus::Tree => self.tree_key(code),
                },
            }
        }
    }

    fn records_key(&mut self, code: KeyCode) {
        let last = self.rows.len(&self.index).saturating_sub(1);
        let anomaly = |forward| {
            self.rows
                .find_anomaly(&self.index, self.data, self.selected, forward)
        };
        let sel = self.selected;
        self.selected = match code {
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
        // Keep the tree on the node holding the selected record.
        if let Some(node) = self.current_record().and_then(|r| self.tree().node_of(r)) {
            self.tree_view.select(&self.index.tree, node);
        }
    }

    fn tree_key(&mut self, code: KeyCode) {
        let tree = &self.index.tree;
        let view = &mut self.tree_view;
        let selected = view.selected().unwrap_or(0);
        match code {
            KeyCode::Down | KeyCode::Char('j') => view.step(tree, 1),
            KeyCode::Up | KeyCode::Char('k') => view.step(tree, -1),
            KeyCode::PageDown => view.step(tree, 20),
            KeyCode::PageUp => view.step(tree, -20),
            KeyCode::Home | KeyCode::Char('g') if !tree.is_empty() => view.select(tree, 0),
            KeyCode::End | KeyCode::Char('G') => {
                if let Some(last) = view.last(tree) {
                    view.select(tree, last);
                }
            }
            KeyCode::Char(' ') => view.toggle(tree, selected),
            KeyCode::Right | KeyCode::Char('l') if view.is_folded(tree, selected) => {
                view.toggle(tree, selected)
            }
            KeyCode::Left | KeyCode::Char('h') if tree.is_empty() => {}
            KeyCode::Left | KeyCode::Char('h') => {
                if tree.has_children(selected) && !view.is_folded(tree, selected) {
                    view.toggle(tree, selected);
                } else if let Some(parent) = tree.node(selected).parent {
                    view.select(tree, parent);
                }
            }
            KeyCode::Enter => self.focus = Focus::Records,
            KeyCode::Char('n' | 'N') => {
                self.records_key(code);
                return;
            }
            _ => {}
        }
        if let Some(node) = self.tree_view.selected() {
            self.show_node(node);
        }
    }

    fn prompt_key(&mut self, code: KeyCode) {
        let Some(input) = &mut self.prompt else {
            return;
        };
        match code {
            KeyCode::Char(c) if c.is_ascii_digit() && input.len() < 12 => input.push(c),
            KeyCode::Backspace => {
                input.pop();
            }
            KeyCode::Enter => {
                let n: usize = input.parse().unwrap_or(0);
                self.prompt = None;
                self.go_to_page(n);
            }
            KeyCode::Esc => self.prompt = None,
            _ => {}
        }
    }

    fn go_to_page(&mut self, n: usize) {
        let pages = self.tree().pages();
        match n.checked_sub(1).and_then(|i| pages.get(i)) {
            Some(&page) => {
                self.tree_view.select(&self.index.tree, page);
                self.show_node(page);
            }
            None => {
                let more = if self.progress.is_complete() {
                    ""
                } else {
                    " so far"
                };
                self.message = Some(format!("No page {n}: {} pages{more}", pages.len()));
            }
        }
    }

    /// Selects the Begin record of `node` in the list.
    fn show_node(&mut self, node: NodeId) {
        let begin = self.tree().node(node).begin as usize;
        self.selected = self.rows.row_of_record(begin);
        self.top = self.selected;
    }

    fn tree(&self) -> &Tree {
        &self.index.tree
    }

    /// Record of the selected row, the next one for an anomaly row.
    fn current_record(&self) -> Option<u32> {
        let last = self.index.records.len().checked_sub(1)?;
        Some(self.rows.record_at(self.selected).min(last) as u32)
    }

    fn name(&self, node: NodeId) -> String {
        let node = self.tree().node(node);
        let acronym = registry::sf(node.id).map_or("?", |d| d.acronym);
        match node.name {
            Some(name) => format!("{acronym} {}", ebcdic::decode_printable(&name, self.cp)),
            None => acronym.to_owned(),
        }
    }

    fn tree_line(&self, node: NodeId) -> Line<'static> {
        let tree = self.tree();
        let marker = if !tree.has_children(node) {
            "  "
        } else if self.tree_view.is_folded(tree, node) {
            "▸ "
        } else {
            "▾ "
        };
        let mut line = Line::from(format!(
            "{}{marker}{}",
            "  ".repeat(tree.depth(node)),
            self.name(node)
        ));
        if let Some(n) = tree.page_number(node) {
            line.push_span(Span::from(format!("  #{n}")).fg(Color::DarkGray));
        }
        let n = tree.node(node);
        if n.last.is_some() && !n.has_end {
            line.push_span(Span::from("  ! no End").fg(Color::Red));
        }
        line
    }

    fn record_line(&self, row: usize) -> Line<'static> {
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

    /// Path to the selected record, or the prompt, or a message.
    fn status(&self) -> Line<'static> {
        if let Some(input) = &self.prompt {
            return Line::from(format!("Go to page: {input}▏  (Enter, Esc)")).bold();
        }
        if let Some(message) = &self.message {
            return Line::from(message.clone()).fg(Color::Yellow);
        }
        let tree = self.tree();
        let Some(node) = self.current_record().and_then(|r| tree.node_of(r)) else {
            return Line::from(HELP).fg(Color::DarkGray);
        };
        let mut path: Vec<_> = tree.ancestors(node).collect();
        path.reverse();
        let mut text = path
            .iter()
            .map(|&id| self.name(id))
            .collect::<Vec<_>>()
            .join(" › ");
        if let Some(page) = path.iter().find_map(|&id| tree.page_number(id)) {
            text.push_str(&format!("   page {page}/{}", tree.pages().len()));
        }
        Line::from(text)
    }

    fn block(&self, title: String, focus: Focus) -> Block<'static> {
        let block = Block::bordered().title(title);
        if self.focus == focus {
            block.border_style(Style::new().fg(Color::Cyan))
        } else {
            block
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        let indexing = !self.progress.is_complete();
        let [main, status_area, gauge_area] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(u16::from(indexing)),
        ])
        .areas(frame.area());
        let [tree_area, list_area] =
            Layout::horizontal([Constraint::Percentage(30), Constraint::Min(1)]).areas(main);

        self.draw_tree(frame, tree_area);
        self.draw_records(frame, list_area);
        frame.render_widget(self.status(), status_area);

        if indexing {
            let ratio = self.progress.ratio();
            let gauge = Gauge::default()
                .ratio(ratio)
                .label(format!("Indexing {:.0}%", ratio * 100.0));
            frame.render_widget(gauge, gauge_area);
        }
    }

    fn draw_tree(&mut self, frame: &mut Frame, area: Rect) {
        let height = area.height.saturating_sub(2) as usize;
        let nodes = self.tree_view.rows(&self.index.tree, height);
        let selected = self
            .tree_view
            .selected()
            .and_then(|s| nodes.iter().position(|&n| n == s));
        let items: Vec<Line> = nodes.iter().map(|&n| self.tree_line(n)).collect();
        let title = format!(" {} pages ", self.tree().pages().len());
        let list = List::new(items)
            .block(self.block(title, Focus::Tree))
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        frame.render_stateful_widget(
            list,
            area,
            &mut ListState::default().with_selected(selected),
        );
    }

    fn draw_records(&mut self, frame: &mut Frame, area: Rect) {
        // Build visible rows only: the index may hold millions of entries.
        let height = (area.height.saturating_sub(2) as usize).max(1);
        let len = self.rows.len(&self.index);
        // Scroll just enough to show the selection, without leaving empty rows at the end.
        self.top = self
            .top
            .clamp(self.selected.saturating_sub(height - 1), self.selected)
            .min(len.saturating_sub(height));
        let start = self.top;
        let end = (start + height).min(len);
        let items: Vec<Line> = (start..end).map(|row| self.record_line(row)).collect();
        let title = format!(
            " {} — {} — {} records, {} anomalies ",
            self.path,
            self.envelope.name(),
            self.index.records.len(),
            self.index.anomalies.len()
        );
        let list = List::new(items)
            .block(
                self.block(title, Focus::Records)
                    .title_bottom(format!(" {HELP} ")),
            )
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut view = ListState::default().with_selected(Some(self.selected - start));
        frame.render_stateful_widget(list, area, &mut view);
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

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn sample() -> AfpFile {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample.afp"
        );
        AfpFile::open(path).unwrap()
    }

    fn app(data: &[u8]) -> App<'_> {
        let envelope = envelope::detect(data);
        let mut app = App::new("sample.afp".into(), data, envelope);
        app.index = Index::build_with(data, envelope);
        app.rows.update(&app.index);
        app.progress.done = app.progress.total;
        app
    }

    fn screen(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(140, 20)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let line: String = (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect();
                line.trim_end().to_owned() + "\n"
            })
            .collect()
    }

    #[test]
    fn go_to_page_selects_its_begin_and_shows_the_path() {
        let file = sample();
        let mut app = app(file.bytes());
        app.prompt = Some(String::new());
        for c in [KeyCode::Char('4'), KeyCode::Enter] {
            app.prompt_key(c);
        }
        let screen = screen(&mut app);
        println!("{screen}");
        let rec = app.current_record().unwrap();
        assert_eq!(app.tree().node_of(rec), Some(app.tree().pages()[3]));
        assert!(screen.contains("BDT DOC00001 › BNG PGP00003 › BPG PGN00004   page 4/4"));
        assert!(screen.contains("▸ BPG PGN00004  #4"));
    }

    #[test]
    fn missing_page_is_reported() {
        let file = sample();
        let mut app = app(file.bytes());
        app.go_to_page(9);
        assert!(screen(&mut app).contains("No page 9: 4 pages"));
    }

    #[test]
    fn tree_moves_the_record_list() {
        let file = sample();
        let mut app = app(file.bytes());
        app.focus = Focus::Tree;
        app.tree_key(KeyCode::Char('G'));
        // Last visible node: the folded page 4.
        let page4 = app.tree().pages()[3];
        assert_eq!(app.tree_view.selected(), Some(page4));
        app.tree_key(KeyCode::Right);
        app.tree_key(KeyCode::Down);
        let bag = app.tree_view.selected().unwrap();
        assert_eq!(app.tree().node(bag).parent, Some(page4));
        assert_eq!(app.current_record(), Some(app.tree().node(bag).begin));
        // Records drive the tree back.
        app.focus = Focus::Records;
        app.records_key(KeyCode::Char('g'));
        assert_eq!(app.tree_view.selected(), Some(0));
    }
}
