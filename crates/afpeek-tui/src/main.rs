//! `afpeek <file.afp>`: the tree, the records with their anomalies, and the
//! selected record in hex and decoded, while the file is indexed in the
//! background; searches run in the UI loop, a slice at a time. Keys are listed
//! in [`HELP`].

mod config;
mod detail;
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
    AfpFile, CodePage, Envelope, Hit, Index, IndexBuilder, NodeId, Progress, Query, Record,
    SearchOptions, Searcher, Tree, ebcdic, envelope, registry, search::QUERY_SYNTAX,
};
use anyhow::{Context, Result};
use config::{Args, Config};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use detail::{Detail, TextColumn};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Gauge, List, ListState},
};
use rows::{Row, Rows, layout_anomalies};
use tree_view::TreeView;

const HELP: &str = "Tab: next panel  ←→ Space: fold  /: search  n/N: match  a/A: anomaly  \
                    t: text EBCDIC/ASCII  p: page  q: quit";

/// Bytes indexed between two updates sent to the UI.
const CHUNK_BYTES: usize = 16 << 20;
/// Bytes searched per UI loop iteration: a few milliseconds.
const SEARCH_BYTES: usize = 32 << 20;

struct Chunk {
    index: Index,
    progress: Progress,
}

fn main() -> Result<()> {
    let args = Args::parse(std::env::args().skip(1))
        .map_err(|e| anyhow::anyhow!("{e}\n\n{}", config::USAGE))?;
    if args.help {
        println!("{}", config::USAGE);
        return Ok(());
    }
    if args.print_config {
        print!("{}", config::EXAMPLE);
        return Ok(());
    }
    let path = args
        .file
        .clone()
        .with_context(|| format!("no file given\n\n{}", config::USAGE))?;
    let (config, warnings) = args.config().map_err(anyhow::Error::msg)?;
    let file = AfpFile::open(&path).with_context(|| format!("opening {path}"))?;
    let data = file.bytes();
    let envelope = envelope::detect(data);
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();

    let mut terminal = ratatui::init();
    let result = thread::scope(|s| {
        let stop = &stop;
        s.spawn(move || index_in_background(data, envelope, tx, stop));
        let mut app = App::new(path, data, envelope, config);
        app.warn(&warnings);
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
    Hex,
    Parts,
}

impl Focus {
    /// Z order on screen: tree, records, then decoded parts, hex.
    const ORDER: [Focus; 4] = [Focus::Tree, Focus::Records, Focus::Parts, Focus::Hex];

    fn cycle(self, forward: bool) -> Focus {
        let i = Self::ORDER.iter().position(|&f| f == self).unwrap_or(0);
        let step = if forward { 1 } else { Self::ORDER.len() - 1 };
        Self::ORDER[(i + step) % Self::ORDER.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptKind {
    Page,
    Search,
}

struct Search<'a> {
    input: String,
    searcher: Searcher<'a>,
    /// In file order.
    hits: Vec<Hit>,
    /// Match shown, once one is found.
    current: Option<usize>,
    progress: Progress,
    /// Matches kept; the search stops beyond.
    max: usize,
}

impl Search<'_> {
    fn is_complete(&self) -> bool {
        self.progress.is_complete() || self.hits.len() >= self.max
    }

    /// Matches starting inside `range`.
    fn within(&self, range: std::ops::Range<u64>) -> &[Hit] {
        let start = self.hits.partition_point(|h| h.range.start < range.start);
        let end = self.hits.partition_point(|h| h.range.start < range.end);
        &self.hits[start..end]
    }
}

struct App<'a> {
    path: String,
    data: &'a [u8],
    envelope: Envelope,
    cp: CodePage,
    config: Config,
    /// Text column of the hex view: `t` toggles it, an ASCII match switches it.
    text_column: TextColumn,
    index: Index,
    rows: Rows,
    progress: Progress,
    focus: Focus,
    /// Selected row of the record list.
    selected: usize,
    /// First row shown in the record list.
    top: usize,
    tree_view: TreeView,
    /// The selected record, decoded when it changes.
    detail: Option<Detail>,
    /// Page number after `p`, or search after `/`, being typed.
    prompt: Option<(PromptKind, String)>,
    search: Option<Search<'a>>,
    message: Option<String>,
}

impl<'a> App<'a> {
    fn new(path: String, data: &'a [u8], envelope: Envelope, config: Config) -> Self {
        Self {
            path,
            data,
            envelope,
            cp: config.code_page,
            text_column: config.text_column(),
            config,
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
            detail: None,
            prompt: None,
            search: None,
            message: None,
        }
    }

    /// Shows configuration problems until the first key.
    fn warn(&mut self, warnings: &[String]) {
        self.message = match warnings {
            [] => None,
            [one] => Some(one.clone()),
            [first, rest @ ..] => Some(format!("{first} (+{} more)", rest.len())),
        };
    }

    fn run(&mut self, terminal: &mut DefaultTerminal, rx: &mpsc::Receiver<Chunk>) -> Result<()> {
        loop {
            while let Ok(chunk) = rx.try_recv() {
                self.index.append(chunk.index);
                self.rows.update(&self.index);
                self.progress = chunk.progress;
            }
            self.advance_search();
            terminal.draw(|frame| self.draw(frame))?;

            // Poll often while indexing or searching, to refresh the screen.
            let searching = self.search.as_ref().is_some_and(|s| !s.is_complete());
            let ms = if self.progress.is_complete() && !searching {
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
            if !self.handle_key(key.code) {
                return Ok(());
            }
        }
    }

    /// Returns `false` to quit.
    fn handle_key(&mut self, code: KeyCode) -> bool {
        self.message = None;
        if self.prompt.is_some() {
            self.prompt_key(code);
            return true;
        }
        match code {
            KeyCode::Char('q') | KeyCode::Esc => return false,
            KeyCode::Tab => self.focus = self.focus.cycle(true),
            KeyCode::BackTab => self.focus = self.focus.cycle(false),
            KeyCode::Char('p') => self.prompt = Some((PromptKind::Page, String::new())),
            KeyCode::Char('/') => self.prompt = Some((PromptKind::Search, String::new())),
            KeyCode::Char('n') => self.next_hit(true),
            KeyCode::Char('N') => self.next_hit(false),
            KeyCode::Char('a') => self.next_anomaly(true),
            KeyCode::Char('A') => self.next_anomaly(false),
            KeyCode::Char('t') => self.text_column = self.text_column.toggled(self.cp),
            code => self.key(code),
        }
        true
    }

    fn key(&mut self, code: KeyCode) {
        match (self.focus, code) {
            (Focus::Records, _) => self.records_key(code),
            (Focus::Tree, _) => self.tree_key(code),
            (focus, code) => {
                self.sync_detail();
                if let Some(detail) = &mut self.detail {
                    match focus {
                        Focus::Hex => detail.hex_key(code),
                        _ => detail.parts_key(code),
                    }
                }
            }
        }
    }

    /// Decodes the selected record if it changed.
    fn sync_detail(&mut self) {
        let Some(rec) = self.current_record().map(|r| r as usize) else {
            self.detail = None;
            return;
        };
        let records = &self.index.records;
        // The last indexed record may continue in records indexed since.
        let stale = |d: &Detail| d.rec != rec || (d.rec + 1 == d.seen && d.seen < records.len());
        if self.detail.as_ref().is_none_or(stale) {
            self.detail = Some(Detail::new(self.data, records, rec, self.cp));
        }
    }

    fn records_key(&mut self, code: KeyCode) {
        let last = self.rows.len(&self.index).saturating_sub(1);
        let sel = self.selected;
        self.selected = match code {
            KeyCode::Down | KeyCode::Char('j') => sel + 1,
            KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
            KeyCode::PageDown => sel + 20,
            KeyCode::PageUp => sel.saturating_sub(20),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => last,
            KeyCode::Enter => {
                self.focus = Focus::Parts;
                sel
            }
            _ => sel,
        }
        .min(last);
        self.sync_tree();
    }

    /// Keeps the tree on the node holding the selected record.
    fn sync_tree(&mut self) {
        if let Some(node) = self.current_record().and_then(|r| self.tree().node_of(r)) {
            self.tree_view.select(&self.index.tree, node);
        }
    }

    fn next_anomaly(&mut self, forward: bool) {
        let found = self
            .rows
            .find_anomaly(&self.index, self.data, self.selected, forward);
        match found {
            Some(row) => {
                self.selected = row;
                self.sync_tree();
            }
            None => self.message = Some("No more anomalies".into()),
        }
    }

    /// Starts a search, replacing the previous one.
    fn start_search(&mut self, input: String) {
        let options = SearchOptions {
            cp: self.cp,
            case: self.config.case,
        };
        let query =
            Query::parse(&input, &options).and_then(|q| Searcher::new(self.data, q, self.cp));
        match query {
            Ok(searcher) => {
                self.search = Some(Search {
                    input,
                    searcher,
                    hits: Vec::new(),
                    current: None,
                    progress: Progress {
                        done: 0,
                        total: self.data.len() as u64,
                    },
                    max: self.config.max_matches,
                });
                self.advance_search();
            }
            Err(e) => self.message = Some(format!("Search: {e}")),
        }
    }

    /// Searches one more slice, and shows the first match after the hex cursor,
    /// as vim does: repeating a search moves on.
    fn advance_search(&mut self) {
        let from = match (&self.detail, self.current_record()) {
            (Some(d), Some(r)) if d.rec == r as usize => d.cursor + 1,
            (_, Some(r)) => self.index.records[r as usize].offset,
            _ => 0,
        };
        let Some(search) = &mut self.search else {
            return;
        };
        if !search.is_complete() {
            search.progress = search.searcher.advance(
                &self.index,
                self.progress.done,
                SEARCH_BYTES,
                &mut search.hits,
            );
            search.hits.truncate(search.max);
        }
        if search.current.is_some() {
            return;
        }
        let after = search.hits.iter().position(|h| h.range.start >= from);
        let first = match after {
            Some(i) => Some(i),
            // Wrap only once nothing more can come after the selection.
            None if search.is_complete() && !search.hits.is_empty() => Some(0),
            None => None,
        };
        match first {
            Some(i) => {
                self.go_to_hit(i);
                if after.is_none() {
                    self.message = Some("Search wrapped".into());
                }
            }
            None if search.is_complete() => {
                self.message = Some(format!("No match for {}", search.input));
                self.search = None;
            }
            None => {}
        }
    }

    fn next_hit(&mut self, forward: bool) {
        let Some(search) = &self.search else {
            self.message = Some("No search: / to start one".into());
            return;
        };
        let Some(current) = search.current else {
            return;
        };
        let len = search.hits.len();
        let next = if forward {
            current + 1
        } else {
            current + len - 1
        } % len;
        let wrapped = if forward {
            next < current
        } else {
            next > current
        };
        if wrapped && !search.is_complete() {
            self.message = Some("Still searching".into());
            return;
        }
        self.go_to_hit(next);
        if wrapped {
            self.message = Some("Search wrapped".into());
        }
    }

    /// Selects the record of match `i` and puts the hex cursor on it.
    fn go_to_hit(&mut self, i: usize) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.current = Some(i);
        let hit = search.hits[i].clone();
        // Show text in the encoding it was found in.
        match hit.encoding {
            Some(afpeek_core::TextEncoding::Ascii) => self.text_column = TextColumn::Ascii,
            Some(afpeek_core::TextEncoding::Ebcdic(cp)) => {
                self.text_column = TextColumn::Ebcdic(cp)
            }
            _ => {}
        }
        // Bytes between records: show the record that follows.
        let rec = hit.rec.map_or_else(
            || {
                self.index
                    .records
                    .partition_point(|r| r.offset < hit.range.start)
            },
            |r| r as usize,
        );
        let last = self.rows.len(&self.index).saturating_sub(1);
        self.selected = self.rows.row_of_record(rec).min(last);
        self.sync_tree();
        self.sync_detail();
        if let Some(detail) = &mut self.detail
            && hit.rec.is_some()
        {
            detail.set_cursor(hit.range.start);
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
            _ => {}
        }
        if let Some(node) = self.tree_view.selected() {
            self.show_node(node);
        }
    }

    fn prompt_key(&mut self, code: KeyCode) {
        let Some((kind, input)) = &mut self.prompt else {
            return;
        };
        let kind = *kind;
        match (code, kind) {
            (KeyCode::Char(c), PromptKind::Page) if c.is_ascii_digit() && input.len() < 12 => {
                input.push(c)
            }
            (KeyCode::Char(c), PromptKind::Search) if input.len() < 256 => input.push(c),
            (KeyCode::Backspace, _) => {
                input.pop();
            }
            (KeyCode::Enter, _) => {
                let input = std::mem::take(input);
                self.prompt = None;
                match kind {
                    PromptKind::Page => self.go_to_page(input.parse().unwrap_or(0)),
                    PromptKind::Search => self.start_search(input),
                }
            }
            (KeyCode::Esc, _) => self.prompt = None,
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
                Line::from(format!(" {:>11X}  !! {}", a.offset, a.kind)).fg(Color::Red)
            }
            Row::Record(i) => {
                let rec = &self.index.records[i];
                let found = self
                    .search
                    .as_ref()
                    .is_some_and(|s| !s.within(rec.offset..rec.end()).is_empty());
                let marker = if found {
                    Span::from("●").fg(Color::Yellow)
                } else {
                    Span::from(" ")
                };
                let mut line = Line::from(vec![marker, Span::from(record_text(rec))]);
                // Layout anomalies are computed for visible rows only.
                for a in layout_anomalies(self.data, &self.index, i) {
                    line.push_span(Span::from(format!("  ! {}", a.kind)).fg(Color::Red));
                }
                line
            }
        }
    }

    /// Path to the selected record and the search state, or the prompt, or a message.
    fn status(&self) -> Line<'static> {
        match &self.prompt {
            Some((PromptKind::Page, input)) => {
                return Line::from(format!("Go to page: {input}▏  (Enter, Esc)")).bold();
            }
            Some((PromptKind::Search, input)) => {
                return Line::from(vec![
                    Span::from(format!("/{input}▏")).bold(),
                    Span::from(format!("  {QUERY_SYNTAX}")).fg(Color::DarkGray),
                ]);
            }
            None => {}
        }
        if let Some(message) = &self.message {
            return Line::from(message.clone()).fg(Color::Yellow);
        }
        let mut line = self.breadcrumb();
        if let Some(search) = &self.search {
            let count = search.hits.len();
            let state = match (search.current, search.is_complete()) {
                _ if count >= search.max => format!("{count}+ matches"),
                (Some(i), true) => format!("match {}/{count}", i + 1),
                (Some(i), false) => format!("match {}/{count}…", i + 1),
                (None, _) => format!("searching {:.0}%", search.progress.ratio() * 100.0),
            };
            line.push_span(Span::from(format!("   /{}  {state}", search.input)).fg(Color::Yellow));
        }
        line
    }

    fn breadcrumb(&self) -> Line<'static> {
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
        self.sync_detail();
        let indexing = !self.progress.is_complete();
        let [main, status_area, gauge_area] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(u16::from(indexing)),
        ])
        .areas(frame.area());
        // Left: tree, decoded parts, info. Right: records, hex, as wide as the records.
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(30), Constraint::Min(1)]).areas(main);
        let [tree_area, parts_area, info_area] = Layout::vertical([
            Constraint::Percentage(45),
            Constraint::Min(3),
            Constraint::Length(9),
        ])
        .areas(left);
        let [list_area, hex_area] =
            Layout::vertical([Constraint::Percentage(45), Constraint::Min(1)]).areas(right);

        self.draw_tree(frame, tree_area);
        self.draw_records(frame, list_area);
        self.draw_detail(frame, hex_area, parts_area, info_area);
        frame.render_widget(self.status(), status_area);

        if indexing {
            let ratio = self.progress.ratio();
            let gauge = Gauge::default()
                .ratio(ratio)
                .label(format!("Indexing {:.0}%", ratio * 100.0));
            frame.render_widget(gauge, gauge_area);
        }
    }

    fn draw_detail(
        &mut self,
        frame: &mut Frame,
        hex_area: Rect,
        parts_area: Rect,
        info_area: Rect,
    ) {
        let hex_block = self.block(format!(" Hex — {} ", self.text_column.name()), Focus::Hex);
        let parts_title = match self.detail.as_ref().map(|d| self.index.records[d.rec]) {
            Some(r) if r.is_line_data() => " Line data ".to_owned(),
            Some(r) => format!(" {} ", registry::display_name(r.id)),
            None => " Decoded ".to_owned(),
        };
        let parts_block = self.block(parts_title, Focus::Parts);
        let info_block = Block::bordered().title(" Info ");
        let Some(detail) = &mut self.detail else {
            frame.render_widget(hex_block, hex_area);
            frame.render_widget(parts_block, parts_area);
            frame.render_widget(info_block, info_area);
            return;
        };
        let focused = self.focus == Focus::Hex;
        detail.hits = self.search.as_ref().map_or_else(Vec::new, |s| {
            let rec = &self.index.records[detail.rec];
            s.within(rec.offset..rec.end())
                .iter()
                .map(|h| h.range.clone())
                .collect()
        });
        detail.draw_hex(
            frame,
            hex_area,
            hex_block,
            self.data,
            self.text_column,
            focused,
        );
        detail.draw_parts(frame, parts_area, parts_block);
        detail.draw_info(frame, info_area, info_block);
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
        "{:>11X}  {}  {acronym:<6} {:<40}  len={:>5}  flags={:02X}",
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
        sample_named("sample.afp")
    }

    fn sample_named(name: &str) -> AfpFile {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/data/samples/");
        AfpFile::open(format!("{dir}{name}")).unwrap()
    }

    fn app(data: &[u8]) -> App<'_> {
        let envelope = envelope::detect(data);
        let mut app = App::new("sample.afp".into(), data, envelope, Config::default());
        app.index = Index::build_with(data, envelope);
        app.rows.update(&app.index);
        app.progress.done = app.progress.total;
        app
    }

    fn screen(app: &mut App) -> String {
        screen_sized(app, 140, 40)
    }

    fn screen_sized(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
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
        app.prompt = Some((PromptKind::Page, String::new()));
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

    /// Selects the first record with this acronym.
    fn select(app: &mut App, acronym: &str) {
        let id = registry::sf_by_acronym(acronym).unwrap().id;
        let rec = app.index.records.iter().position(|r| r.id == id).unwrap();
        app.selected = app.rows.row_of_record(rec);
        app.sync_detail();
    }

    fn damaged() -> AfpFile {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample-damaged.afp"
        );
        AfpFile::open(path).unwrap()
    }

    fn detail<'a>(app: &'a App) -> &'a Detail {
        app.detail.as_ref().unwrap()
    }

    #[test]
    fn selected_record_is_shown_in_hex_and_decoded() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "BDT");
        let screen = screen_sized(&mut app, 140, 45);
        assert!(screen.contains("┌ Begin Document ─"));
        assert!(screen.contains("C2FE1  5A 00 18 D3 A8 A8 00 00 00 C4 D6 C3 F0 F0 F0 F0"));
        assert!(screen.contains("└┘ └SFL┘ └SFType┘ └┘ └Res┘ └DocName─"));
        assert!(screen.contains("│DocName  \"DOC00001\""));
        assert!(screen.contains("│  GCSGID  X'FFFF' All characters in the "));
        // The info sheet describes the selected field.
        assert!(screen.contains("│Offset 0–7, CHAR, mandatory"));
        assert!(screen.contains("│MO:DCA Reference, p. 138"));
    }

    #[test]
    fn cursor_and_selected_part_follow_each_other() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "MCF");
        app.focus = Focus::Parts;
        assert_eq!(
            detail(&app).selected_part().unwrap().label,
            "Repeating group 1"
        );
        // Down to the first FQN: the cursor moves to its first byte.
        for _ in 0..2 {
            app.key(KeyCode::Down);
        }
        let fqn = detail(&app).selected_part().unwrap().clone();
        assert_eq!(fqn.label, "X'02' Fully Qualified Name");
        assert_eq!(detail(&app).cursor, fqn.range.start);
        // In hex, moving the cursor selects the innermost part under it.
        app.focus = Focus::Hex;
        for _ in 0..4 {
            app.key(KeyCode::Right);
        }
        assert_eq!(detail(&app).selected_part().unwrap().label, "FQName");
        app.key(KeyCode::Left);
        assert_eq!(detail(&app).selected_part().unwrap().label, "FQNFmt");
        let screen = screen(&mut app);
        assert!(screen.contains("│Specifies the GID format"));
        assert!(screen.contains("│MO:DCA Reference, p. 365"));
    }

    #[test]
    fn hex_view_scrolls_to_the_cursor() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "OCD");
        app.focus = Focus::Hex;
        app.key(KeyCode::End);
        let rec = app.index.records[detail(&app).rec];
        assert_eq!(detail(&app).cursor, rec.end() - 1);
        // The last byte is at offset + length (the 0x5A precedes the length); 16 bytes per row.
        let last_row = rec.offset + u64::from(rec.length) / 16 * 16;
        assert!(screen(&mut app).contains(&format!("{last_row:>10X}  ")));
    }

    #[test]
    fn hex_rows_fill_the_width() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "MCF");
        let screen = screen_sized(&mut app, 200, 45);
        // The hex panel is 140 columns wide: 24 bytes per row.
        let start = app.index.records[detail(&app).rec].offset;
        assert!(screen.contains(&format!("{:>10X}  ", start + 24)));
        // Down moves one row, from the first group after the introducer.
        app.focus = Focus::Hex;
        app.key(KeyCode::Down);
        assert_eq!(detail(&app).cursor, start + 9 + 24);
    }

    #[test]
    fn tab_cycles_through_panels() {
        let file = sample();
        let mut app = app(file.bytes());
        let mut seen = vec![app.focus];
        for _ in 0..4 {
            app.handle_key(KeyCode::Tab);
            seen.push(app.focus);
        }
        // Z order: tree, records on the first row, decoded parts, hex on the second.
        assert_eq!(
            seen,
            [
                Focus::Records,
                Focus::Parts,
                Focus::Hex,
                Focus::Tree,
                Focus::Records
            ]
        );
        assert_eq!(Focus::Tree.cycle(false), Focus::Hex);
        app.records_key(KeyCode::Enter);
        assert_eq!(app.focus, Focus::Parts);
    }

    #[test]
    fn decoding_anomalies_are_listed() {
        let file = damaged();
        let mut app = app(file.bytes());
        select(&mut app, "IMM");
        let screen = screen_sized(&mut app, 140, 45);
        assert!(screen.contains("invalid extension length 212"));
        assert!(screen.contains("MMPName missing or cut short"));
    }

    fn type_search(app: &mut App, input: &str) {
        app.handle_key(KeyCode::Char('/'));
        for c in input.chars() {
            app.handle_key(KeyCode::Char(c));
        }
        app.handle_key(KeyCode::Enter);
    }

    fn acronym(app: &App) -> &'static str {
        let rec = app.current_record().unwrap();
        registry::sf(app.index.records[rec as usize].id)
            .unwrap()
            .acronym
    }

    #[test]
    fn search_shows_matches_in_turn() {
        let file = sample();
        let mut app = app(file.bytes());
        type_search(&mut app, "DOC00001");
        assert_eq!(acronym(&app), "BDT");
        // The hex cursor is on the match, inside the name.
        assert_eq!(detail(&app).selected_part().unwrap().label, "DocName");
        let screen = screen(&mut app);
        assert!(screen.contains("/DOC00001  match 1/2"));
        assert!(screen.contains("│●      C2FE1  D3A8A8  BDT"));
        app.next_hit(true);
        assert_eq!(acronym(&app), "EDT");
        app.next_hit(true);
        assert_eq!(acronym(&app), "BDT");
        assert_eq!(app.message.as_deref(), Some("Search wrapped"));
        app.next_hit(false);
        assert_eq!(acronym(&app), "EDT");
    }

    #[test]
    fn matches_are_highlighted_in_hex() {
        let file = sample();
        let mut app = app(file.bytes());
        type_search(&mut app, "x:C4D6C3");
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let highlighted: String = buffer
            .content()
            .iter()
            .filter(|c| c.bg == Color::Yellow)
            .map(|c| c.symbol())
            .collect();
        // Three bytes in hex, then their EBCDIC text.
        assert_eq!(highlighted, "C4D6C3DOC");
    }

    #[test]
    fn repeating_a_search_moves_on() {
        let file = sample();
        let mut app = app(file.bytes());
        let mut seen = Vec::new();
        for _ in 0..3 {
            type_search(&mut app, "DOC00001");
            seen.push(acronym(&app));
        }
        assert_eq!(seen, ["BDT", "EDT", "BDT"]);
        assert_eq!(app.message.as_deref(), Some("Search wrapped"));
        // Same with a one-letter search.
        type_search(&mut app, "a");
        let first = app.search.as_ref().unwrap().hits[0].range.start;
        let at = detail(&app).cursor;
        type_search(&mut app, "a");
        assert!(detail(&app).cursor > at, "{first:X} {at:X}");
    }

    #[test]
    fn search_starts_from_the_selection() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "EDT");
        type_search(&mut app, "sf:BPG");
        // No BPG after the EDT: wraps to the first one.
        assert_eq!(acronym(&app), "BPG");
        assert_eq!(app.search.as_ref().unwrap().current, Some(0));
    }

    #[test]
    fn search_errors_are_reported() {
        let file = sample();
        let mut app = app(file.bytes());
        type_search(&mut app, "sf:XYZ");
        assert_eq!(
            app.message.as_deref(),
            Some("Search: unknown structured field XYZ")
        );
        type_search(&mut app, "zzzzzz");
        assert_eq!(app.message.as_deref(), Some("No match for zzzzzz"));
        assert!(app.search.is_none());
        app.next_hit(true);
        assert_eq!(app.message.as_deref(), Some("No search: / to start one"));
    }

    #[test]
    fn search_runs_while_indexing() {
        let file = sample();
        let data = file.bytes();
        let mut app = App::new("sample.afp".into(), data, Envelope::Sf, Config::default());
        let mut builder = IndexBuilder::new(data, Envelope::Sf);
        let mut chunk = Index::default();
        app.progress = builder.advance(1 << 10, &mut chunk);
        app.index.append(chunk);
        app.rows.update(&app.index);
        type_search(&mut app, "page:4");
        assert!(app.search.as_ref().unwrap().current.is_none());
        assert!(screen(&mut app).contains("/page:4  searching"));
        // The rest of the file arrives: the page is found.
        let mut chunk = Index::default();
        app.progress = builder.advance(usize::MAX, &mut chunk);
        app.index.append(chunk);
        app.rows.update(&app.index);
        app.advance_search();
        assert_eq!(acronym(&app), "BPG");
        assert_eq!(app.tree_view.selected(), Some(app.tree().pages()[3]));
    }

    #[test]
    fn anomalies_have_their_own_keys() {
        let file = damaged();
        let mut app = app(file.bytes());
        // Stray bytes before BDT, then the IMM extension, then the NOP padding,
        // whatever the focus.
        for focus in Focus::ORDER {
            app.focus = focus;
            app.handle_key(KeyCode::Char('g'));
            app.selected = 0;
            app.handle_key(KeyCode::Char('a'));
            assert_eq!(app.rows.get(app.selected), Row::Anomaly(0), "{focus:?}");
            app.handle_key(KeyCode::Char('a'));
            assert_eq!(acronym(&app), "IMM");
            app.handle_key(KeyCode::Char('a'));
            assert_eq!(acronym(&app), "NOP");
            app.handle_key(KeyCode::Char('A'));
            assert_eq!(acronym(&app), "IMM");
        }
    }

    #[test]
    fn text_column_follows_the_match_encoding() {
        let file = sample();
        let mut app = app(file.bytes());
        assert!(screen(&mut app).contains("┌ Hex — CP500 "));
        // "glyf" is an ASCII table tag in the embedded TrueType font.
        type_search(&mut app, "glyf");
        let screen = screen(&mut app);
        assert!(screen.contains("┌ Hex — ASCII "));
        assert!(screen.contains("glyf"));
        type_search(&mut app, "DOC00001");
        assert_eq!(app.text_column, TextColumn::Ebcdic(CodePage::Cp500));
        app.handle_key(KeyCode::Char('t'));
        assert_eq!(app.text_column, TextColumn::Ascii);
        app.handle_key(KeyCode::Char('t'));
        assert_eq!(app.text_column, TextColumn::Ebcdic(CodePage::Cp500));
    }

    #[test]
    fn configuration_sets_search_and_display() {
        let file = sample();
        let data = file.bytes();
        let config = Config {
            case: afpeek_core::Case::Sensitive,
            max_matches: 3,
            code_page: CodePage::Cp037,
            ascii: true,
        };
        let mut app = App::new("sample.afp".into(), data, Envelope::Sf, config);
        app.index = Index::build(data);
        app.rows.update(&app.index);
        app.progress.done = app.progress.total;
        assert!(screen(&mut app).contains("┌ Hex — ASCII "));
        // Sensitive: "lorem" alone, not "Lorem".
        type_search(&mut app, "lorem");
        let search = app.search.as_ref().unwrap();
        assert_eq!(search.hits.len(), 3);
        assert!(screen(&mut app).contains("/lorem  3+ matches"));
        // \c in the query still ignores case.
        type_search(&mut app, "LOREM\\c");
        assert!(app.search.is_some());
        type_search(&mut app, "LOREM");
        assert_eq!(app.message.as_deref(), Some("No match for LOREM"));
        // The EBCDIC match switched the text column to the configured code page.
        assert!(screen(&mut app).contains("┌ Hex — CP037 "));
    }

    #[test]
    fn configuration_warnings_are_shown() {
        let file = sample();
        let mut app = app(file.bytes());
        app.warn(&["config.toml: unknown setting a.b".into(), "x".into()]);
        assert!(screen(&mut app).contains("config.toml: unknown setting a.b (+1 more)"));
        app.handle_key(KeyCode::Down);
        assert!(app.message.is_none());
    }

    #[test]
    fn presentation_text_shows_control_sequences() {
        let file = sample();
        let mut app = app(file.bytes());
        type_search(&mut app, "Lorem");
        // The match is in the text of a Transparent Data sequence.
        assert_eq!(detail(&app).selected_part().unwrap().label, "TRNDATA");
        app.focus = Focus::Parts;
        app.handle_key(KeyCode::Up);
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│  TRN Transparent Data  \"Lorem"));
        assert!(screen.contains("│    TYPE  X'DB' Transparent Data"));
        assert!(screen.contains("│PTOCA Reference, p. 115"));
        assert!(screen.contains("└TRNDATA─"));
    }

    #[test]
    fn image_data_split_over_ipds() {
        let file = sample();
        let mut app = app(file.bytes());
        let ipd = registry::sf_by_acronym("IPD").unwrap().id;
        let ipds: Vec<_> = (0..app.index.records.len())
            .filter(|&i| app.index.records[i].id == ipd)
            .collect();
        // A middle IPD of the second image: only Image Data, begun and ended elsewhere.
        app.selected = app.rows.row_of_record(ipds[3]);
        app.sync_detail();
        app.focus = Focus::Parts;
        app.handle_key(KeyCode::Down);
        assert_eq!(
            detail(&app).selected_part().unwrap().label,
            "X'FE92' Image Data (continued, continues)"
        );
        let screen = screen_sized(&mut app, 160, 50);
        assert!(
            screen.contains("│    DATA (continued)  8192 bytes"),
            "{screen}"
        );
        assert!(screen.contains("│Self-defining field, extended format"));
        assert!(screen.contains("│IOCA Reference, p. 73"));
    }

    #[test]
    fn graphics_show_segments_and_orders() {
        let file = sample();
        let mut app = app(file.bytes());
        let gad = registry::sf_by_acronym("GAD").unwrap().id;
        let gad = (0..app.index.records.len())
            .find(|&i| app.index.records[i].id == gad)
            .unwrap();
        app.selected = app.rows.row_of_record(gad);
        app.sync_detail();
        app.focus = Focus::Parts;
        while !detail(&app)
            .selected_part()
            .unwrap()
            .label
            .starts_with("GBOX")
        {
            app.handle_key(KeyCode::Down);
        }
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│  Segment 1"), "{screen}");
        assert!(screen.contains("│    GBOX Box at Given Position"));
        assert!(screen.contains("│Drawing order X'C0', long format"));
        assert!(screen.contains("│GOCA for AFP Reference, p. 90"));
    }

    #[test]
    fn bar_codes_show_their_special_functions() {
        let file = sample_named("sample-barcode.afp");
        let mut app = app(file.bytes());
        let bda = registry::sf_by_acronym("BDA").unwrap().id;
        let qr = (0..app.index.records.len())
            .filter(|&i| app.index.records[i].id == bda)
            .nth(1)
            .unwrap();
        app.selected = app.rows.row_of_record(qr);
        app.sync_detail();
        app.focus = Focus::Parts;
        while !detail(&app)
            .selected_part()
            .unwrap()
            .label
            .starts_with("QR Code")
        {
            app.handle_key(KeyCode::Down);
        }
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│  BSA Bar Code Symbol Data"), "{screen}");
        assert!(
            screen.contains("│Special functions, bar code type X'20'"),
            "{screen}"
        );
        assert!(screen.contains("│BCOCA Reference, p. 131"));
    }

    #[test]
    fn font_resources_show_their_groups() {
        let file = sample_named("sample-font.afp");
        let mut app = app(file.bytes());
        let cpi = registry::sf_by_acronym("CPI").unwrap().id;
        let cpi = (0..app.index.records.len())
            .find(|&i| app.index.records[i].id == cpi)
            .unwrap();
        app.selected = app.rows.row_of_record(cpi);
        app.sync_detail();
        app.focus = Focus::Parts;
        while detail(&app).selected_part().unwrap().label != "CodePoint" {
            app.handle_key(KeyCode::Down);
        }
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│Repeating group 1"), "{screen}");
        assert!(screen.contains("│  CodePoint  193"), "{screen}");
        assert!(screen.contains("│FOCA Reference, p. 140"), "{screen}");
    }
}
