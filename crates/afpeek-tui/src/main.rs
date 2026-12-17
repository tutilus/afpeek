//! `afpeek <file.afp>`: the file in a central view (summary, records or raw bytes)
//! with its tree and a panel of details, matches, anomalies and changes, while it is
//! indexed in the background; searches run in the UI loop, a slice at a time.
//! Keys are listed by `?` ([`help_lines`]), commands by Space ([`palette`]).

mod adder;
mod complete;
mod config;
mod detail;
mod editor;
mod export;
mod field_edit;
mod hex_edit;
mod list;
mod palette;
mod raw_view;
mod rows;
mod tree_view;
mod view;

use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use adder::{Adder, What};
use afpeek_core::{
    AfpFile, CodePage, EditError, Edits, Envelope, Hit, Index, IndexBuilder, MatchCounts, NodeId,
    Part, Progress, Query, QueryError, Record, Role, SearchOptions, Searcher, SfId, Summary,
    TextEncoding, Tree, decode_in, describe, ebcdic,
    edit::{Addition, Change, Expected},
    envelope,
    registry::{self, SfType},
    search::QUERY_SYNTAX,
};
use anyhow::{Context, Result};
use complete::Completion;
use config::{Args, Config};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use detail::{Detail, TextColumn};
use editor::{Action, Editor};
use export::{Choice, Export, Menu};
use field_edit::FieldEditor;
use hex_edit::Draft;
use palette::{Palette, Run};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, Gauge, List, ListState, Paragraph, Wrap},
};
use raw_view::RawView;
use rows::{Row, Rows, layout_anomalies};
use tree_view::TreeView;
use view::{Panel, Screen, Tab, TextScroll, View, scroll_arrows};

/// Bytes indexed between two updates sent to the UI.
const CHUNK_BYTES: usize = 16 << 20;
/// Bytes shown on each side of a match in the Matches tab.
const MATCH_CONTEXT: usize = 16;
/// List width below which lines hold less.
const COMPACT: u16 = 80;
/// Bytes extracted per UI loop iteration.
const EXPORT_BYTES: usize = 16 << 20;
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
    if args.version {
        println!("afpeek {}", env!("CARGO_PKG_VERSION"));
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
    let first = AfpFile::open(&path).with_context(|| format!("opening {path}"))?;
    let mut terminal = ratatui::init();
    let mut result = explore(&mut terminal, first, path, config.clone(), |app| {
        app.warn(&warnings)
    });
    // A file just written, opened in place of the one it comes from.
    while let Ok(Some(Reopen {
        path,
        screen,
        cursor,
    })) = result
    {
        result = AfpFile::open(&path)
            .with_context(|| format!("opening {path}"))
            .and_then(|file| {
                explore(&mut terminal, file, path, config.clone(), |app| {
                    app.screen = screen;
                    app.focus = screen.view.panel();
                    app.raw.go_to(cursor);
                    app.message = Some(format!("Opened {}", app.path));
                })
            });
    }
    ratatui::restore();
    result.map(|_| ())
}

/// Runs the UI on a file, indexed in the background; returns the next file to open.
fn explore(
    terminal: &mut DefaultTerminal,
    file: AfpFile,
    path: String,
    config: Config,
    prepare: impl FnOnce(&mut App),
) -> Result<Option<Reopen>> {
    let data = file.bytes();
    let envelope = envelope::detect(data);
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();

    thread::scope(|s| {
        let stop = &stop;
        s.spawn(move || index_in_background(data, envelope, tx, stop));
        let mut app = App::new(path, data, envelope, config);
        prepare(&mut app);
        let result = app.run(terminal, &rx);
        stop.store(true, Ordering::Relaxed);
        result.map(|()| app.reopen)
    })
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

/// A file to open in place of the current one, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reopen {
    path: String,
    screen: Screen,
    /// Of the raw view.
    cursor: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptKind {
    Page,
    /// Offset in the raw view.
    Offset,
    Search,
    /// File to extract this to.
    Extract(Choice),
    /// File to save the changes to.
    Save,
}

/// A question answered by `y`, any other key meaning no.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Confirm {
    question: String,
    then: Then,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Then {
    Quit,
    Delete(std::ops::Range<u32>),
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
    counts: MatchCounts,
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
    /// Labeled boxes under the bytes of the hex view: `b` toggles them.
    boxes: bool,
    index: Index,
    rows: Rows,
    progress: Progress,
    /// When indexing started, for its throughput.
    started: Instant,
    /// How long indexing took, once complete.
    indexed_in: Option<Duration>,
    summary_scroll: TextScroll,
    screen: Screen,
    /// Always one of the panels shown.
    focus: Panel,
    /// The focused panel takes the whole screen (`z`).
    zoom: bool,
    /// With the tree beside it, when it is the center (`T` then).
    zoom_tree: bool,
    /// Keys popup (`?`), closed by any key but those scrolling it.
    help: bool,
    help_scroll: TextScroll,
    /// What the references say about the selected field (Enter in the details).
    info: bool,
    palette: Option<Palette>,
    /// Selected row of the records: the selected record.
    selected: usize,
    /// First row shown of the records.
    top: usize,
    /// First row shown of the matches and anomalies; their selection is the
    /// current match and the anomaly at or above the selected row.
    matches_top: usize,
    anomalies_top: usize,
    /// Selected change, and first one shown.
    change: usize,
    changes_top: usize,
    tree_view: TreeView,
    /// The selected record, decoded when it changes.
    detail: Option<Detail>,
    /// Page number after `p`, or search after `/`, being typed.
    prompt: Option<(PromptKind, String)>,
    /// Type shown in the search prompt by Tab.
    completion: Option<Completion>,
    /// What to extract (`x`).
    menu: Option<Menu>,
    export: Option<Export>,
    edits: Edits,
    editor: Option<Editor>,
    field_editor: Option<FieldEditor>,
    /// What can be added (`+`).
    adder: Option<Adder>,
    raw: RawView,
    /// The last file written with changes, which `o` opens.
    written: Option<String>,
    reopen: Option<Reopen>,
    /// Bytes being typed in the hex view.
    draft: Option<Draft>,
    confirm: Option<Confirm>,
    /// Changes and warnings, shown with the save prompt.
    changes: Vec<Line<'static>>,
    search: Option<Search<'a>>,
    message: Option<String>,
}

impl<'a> App<'a> {
    fn new(path: String, data: &'a [u8], envelope: Envelope, config: Config) -> Self {
        let screen = Screen {
            view: config.view,
            tree: config.tree,
            bottom: config.panel,
            tab: Tab::Details,
        };
        Self {
            path,
            data,
            envelope,
            cp: config.code_page,
            text_column: config.text_column(),
            boxes: config.boxes,
            config,
            index: Index::default(),
            rows: Rows::default(),
            progress: Progress {
                done: 0,
                total: data.len() as u64,
            },
            started: Instant::now(),
            indexed_in: None,
            summary_scroll: TextScroll::default(),
            focus: screen.view.panel(),
            screen,
            zoom: false,
            zoom_tree: false,
            help: false,
            help_scroll: TextScroll::default(),
            info: false,
            palette: None,
            selected: 0,
            top: 0,
            matches_top: 0,
            anomalies_top: 0,
            change: 0,
            changes_top: 0,
            tree_view: TreeView::default(),
            detail: None,
            prompt: None,
            completion: None,
            menu: None,
            export: None,
            edits: Edits::default(),
            editor: None,
            field_editor: None,
            adder: None,
            raw: RawView::new(data.len() as u64),
            written: None,
            reopen: None,
            draft: None,
            confirm: None,
            changes: Vec::new(),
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
                self.rows.update(&self.index, &self.edits);
                self.progress = chunk.progress;
                if self.progress.is_complete() {
                    self.indexed_in.get_or_insert(self.started.elapsed());
                }
            }
            self.advance_search();
            self.advance_export();
            if self.reopen.is_some() {
                return Ok(());
            }
            terminal.draw(|frame| self.draw(frame))?;

            // Poll often while indexing or searching, to refresh the screen.
            let searching = self.search.as_ref().is_some_and(|s| !s.is_complete());
            let ms = if self.export.is_some() {
                0
            } else if self.progress.is_complete() && !searching {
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
        if self.help {
            match code {
                KeyCode::Down | KeyCode::Up | KeyCode::Char('j' | 'k') => {
                    self.help_scroll.key(code)
                }
                KeyCode::PageDown | KeyCode::PageUp => self.help_scroll.key(code),
                _ => self.help = false,
            }
            return true;
        }
        if let Some(confirm) = self.confirm.take() {
            let yes = matches!(code, KeyCode::Char('y' | 'Y'));
            match confirm.then {
                Then::Quit => return !yes,
                Then::Delete(range) if yes => self.delete(range),
                Then::Delete(_) => {}
            }
            return true;
        }
        if self.prompt.is_some() {
            self.prompt_key(code);
            return true;
        }
        if self.editor.is_some() {
            self.editor_key(code);
            return true;
        }
        if self.field_editor.is_some() {
            self.field_key(code);
            return true;
        }
        if self.adder.is_some() {
            self.adder_key(code);
            return true;
        }
        if self.draft.is_some() {
            self.draft_key(code);
            return true;
        }
        if let Some(palette) = &mut self.palette {
            let action = palette.key(code);
            if action != palette::Action::None {
                self.palette = None;
            }
            return match action {
                palette::Action::Run(Run::Key(code)) => self.command(code),
                palette::Action::Run(Run::Tab(tab)) => {
                    self.show(tab.panels()[0]);
                    true
                }
                _ => true,
            };
        }
        if self.info {
            let scrolls = matches!(
                code,
                KeyCode::Down
                    | KeyCode::Up
                    | KeyCode::PageDown
                    | KeyCode::PageUp
                    | KeyCode::Char('j' | 'k' | 'g' | 'G')
            );
            match &mut self.detail {
                Some(detail) if scrolls => detail.info_scroll.key(code),
                _ => self.info = false,
            }
            return true;
        }
        if self.screen.view == View::Raw && self.raw.typing {
            if let Err(e) = self.raw.type_key(code, self.data, self.text_column) {
                self.message = Some(e);
            }
            return true;
        }
        if self.menu.is_some() {
            self.menu_key(code);
            return true;
        }
        if self.export.is_some() && matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            // `q` stops the extraction before quitting, not to leave half a file.
            let path = self.export.take().map(Export::cancel);
            let path = path.unwrap_or_default();
            self.message = Some(format!("Canceled, {} removed", path.display()));
            return true;
        }
        self.command(code)
    }

    /// Keys when nothing is being typed or asked. Returns `false` to quit.
    fn command(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('q') if self.unsaved() > 0 => {
                let changes = changes_text(self.unsaved());
                self.confirm = Some(Confirm {
                    question: format!("Quit and lose {changes}?"),
                    then: Then::Quit,
                });
            }
            KeyCode::Char('q') => return false,
            KeyCode::Char('x') => self.open_menu(),
            KeyCode::Char('e' | 'E') if self.focus == Panel::Raw => self.type_raw(),
            KeyCode::Char('e' | 'E' | 'd' | 'U' | '+' | '-') if self.raw.edits.changes() > 0 => {
                self.message = Some("Bytes were changed in Raw (3): w to save, u to undo".into());
            }
            KeyCode::Char('d' | 'U' | '+') if self.focus == Panel::Raw => {
                self.message = Some("This changes records: go back to them with Esc first".into());
            }
            KeyCode::Char('e') => self.edit(),
            KeyCode::Char('E') => self.open_draft(),
            KeyCode::Char('d') => self.ask_delete(),
            KeyCode::Char('+') => self.open_adder(),
            KeyCode::Char('-') => self.remove_part(),
            KeyCode::Char('U') => self.restore(),
            KeyCode::Char('u') if self.raw.edits.changes() > 0 => self.undo_raw(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('o') => self.open_written(),
            KeyCode::Char(':') => self.prompt = Some((PromptKind::Offset, String::new())),
            KeyCode::Char('w') => self.ask_save(),
            KeyCode::Esc => self.back(),
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = TextScroll::default();
            }
            KeyCode::Char('z') => {
                self.zoom = !self.zoom;
                self.zoom_tree = false;
            }
            KeyCode::Char(c) if View::from_digit(c).is_some() => {
                self.set_view(View::from_digit(c).unwrap_or_default())
            }
            KeyCode::Tab => self.focus = self.shown().cycle(self.focus, true),
            KeyCode::BackTab => self.focus = self.shown().cycle(self.focus, false),
            KeyCode::Char(' ') => self.palette = Some(Palette::default()),
            KeyCode::Char('T') => self.toggle_tree(),
            KeyCode::Char('i') => self.toggle_bottom(),
            KeyCode::Char('[') => self.next_tab(false),
            KeyCode::Char(']') => self.next_tab(true),
            KeyCode::Char('p') => self.prompt = Some((PromptKind::Page, String::new())),
            KeyCode::Char('/') => self.prompt = Some((PromptKind::Search, String::new())),
            KeyCode::Char('*') => self.search_type(),
            KeyCode::Char('m') => self.toggle_matches(),
            KeyCode::Char('n') => self.next_hit(true),
            KeyCode::Char('N') => self.next_hit(false),
            KeyCode::Char('a') => self.next_anomaly(true),
            KeyCode::Char('A') => self.next_anomaly(false),
            KeyCode::Char('b') => self.boxes = !self.boxes,
            KeyCode::Char('t') => self.text_column = self.text_column.toggled(self.cp),
            code => self.key(code),
        }
        true
    }

    fn key(&mut self, code: KeyCode) {
        match self.focus {
            Panel::Summary if code == KeyCode::Enter => self.show(Panel::List),
            Panel::Summary => self.summary_scroll.key(code),
            Panel::Raw if code == KeyCode::Enter => self.show(Panel::Fields),
            Panel::Raw => self.raw_key(code),
            Panel::List => self.list_key(code),
            Panel::Tree => self.tree_key(code),
            Panel::Fields | Panel::Hex => {
                self.sync_detail();
                let Some(detail) = &mut self.detail else {
                    return;
                };
                match (code, self.focus) {
                    (KeyCode::Enter, _) => self.info = true,
                    (_, Panel::Hex) => detail.hex_key(code),
                    _ => detail.parts_key(code),
                }
            }
            Panel::Matches => self.matches_key(code),
            Panel::Anomalies => self.anomalies_key(code),
            Panel::Changes => self.changes_key(code),
        }
    }

    /// Changes the center, and goes there.
    fn set_view(&mut self, view: View) {
        self.show(view.panel());
    }

    /// Shows `panel` and goes there. Leaves the zoom, unless it is on the center and
    /// `panel` is another one, or the tree beside it.
    fn show(&mut self, panel: Panel) {
        if panel == Panel::Raw && self.screen.view != View::Raw {
            self.raw_from_selection();
        }
        let is_center = View::ALL.iter().any(|v| v.panel() == panel);
        let stays = self.zooms_center() && (is_center || (panel == Panel::Tree && self.zoom_tree));
        self.screen.reveal(panel);
        if !stays {
            self.leave_zoom();
        }
        self.focus = panel;
    }

    fn leave_zoom(&mut self) {
        self.zoom = false;
        self.zoom_tree = false;
    }

    /// Whether the center is zoomed, the tree beside it or not.
    fn zooms_center(&self) -> bool {
        let center = self.focus == self.screen.view.panel();
        self.zoom && (center || (self.zoom_tree && self.focus == Panel::Tree))
    }

    /// What is on the screen: without the bottom panel when the center is zoomed with
    /// the tree.
    fn shown(&self) -> Screen {
        match self.zooms_center() && self.zoom_tree {
            true => Screen {
                tree: true,
                bottom: false,
                ..self.screen
            },
            false => self.screen,
        }
    }

    /// `T`: shows the tree and goes there, or hides it. Beside the center when that is
    /// zoomed, which it stays.
    fn toggle_tree(&mut self) {
        if self.zooms_center() {
            self.zoom_tree = !self.zoom_tree;
            self.screen.tree = self.zoom_tree;
            self.focus = match self.zoom_tree {
                true => Panel::Tree,
                false => self.screen.view.panel(),
            };
            return;
        }
        // Under a zoomed panel, the tree is not seen: shown then.
        let hidden = self.zoom && self.focus != Panel::Tree;
        if self.screen.tree && !hidden {
            self.screen.tree = false;
            self.refocus();
        } else {
            self.show(Panel::Tree);
        }
    }

    /// `i`: shows the bottom panel, or hides it.
    fn toggle_bottom(&mut self) {
        let inside = self.screen.tab.panels().contains(&self.focus);
        // Under a zoomed panel, it is not seen: shown then.
        let hidden = self.zoom && !inside;
        self.screen.bottom = hidden || !self.screen.bottom;
        self.refocus();
    }

    /// Goes to the center if what had the focus is hidden.
    fn refocus(&mut self) {
        self.leave_zoom();
        if !self.screen.has(self.focus) {
            self.focus = self.screen.view.panel();
        }
    }

    /// `[` `]`: another tab of the bottom panel, which keeps the focus, and the zoom,
    /// if it has them.
    fn next_tab(&mut self, forward: bool) {
        let inside = self.screen.tab.panels().contains(&self.focus);
        // When it was not seen, the tab it was left on first.
        if self.screen.bottom && (inside || !self.zoom) {
            self.screen.tab = self.screen.tab.next(forward);
        }
        self.screen.bottom = true;
        if inside && self.screen.has(self.screen.tab.panels()[0]) {
            self.focus = self.screen.tab.panels()[0];
        } else {
            self.refocus();
        }
    }

    /// Esc: leaves the zoom, then the side panels, then the raw bytes, then hides the
    /// bottom panel.
    fn back(&mut self) {
        let center = self.screen.view.panel();
        if self.zooms_center() && self.focus == Panel::Tree {
            self.focus = center;
        } else if self.zoom {
            self.leave_zoom();
        } else if self.focus != center {
            self.focus = center;
        } else if self.screen.view == View::Raw {
            self.set_view(View::Records);
        } else {
            self.screen.bottom = false;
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
            let id = rec as u32;
            let edited = match &self.draft {
                Some(draft) if draft.rec == id => Some(&draft.edited),
                _ => self.edits.edited(id),
            };
            let edited = edited.map(|e| self.edits.in_context(self.data, &self.index, id, e));
            let offset = self.edits.shown(&self.index, id).offset;
            let detail = Detail::new(self.data, records, rec, offset, edited, self.cp);
            self.detail = Some(detail);
        }
    }

    /// Enter goes to the details.
    fn list_key(&mut self, code: KeyCode) {
        if code == KeyCode::Enter {
            self.show(Panel::Fields);
            return;
        }
        let len = self.rows.len(&self.index);
        if let Some(row) = list::step(code, Some(self.selected), len) {
            self.selected = row;
            self.sync_tree();
        }
    }

    /// Moves show the match in the center; Enter goes there.
    fn matches_key(&mut self, code: KeyCode) {
        let Some(search) = &self.search else { return };
        let current = search.current;
        let to = match code {
            KeyCode::Enter => current,
            _ => list::step(code, current, search.hits.len()),
        };
        if let Some(i) = to {
            self.go_to_hit(i);
        }
        self.enter_center(code);
    }

    fn anomalies_key(&mut self, code: KeyCode) {
        let current = self.rows.anomaly_up_to(self.selected);
        let to = match code {
            KeyCode::Enter => current,
            _ => list::step(code, current, self.index.anomalies.len()),
        };
        if let Some(k) = to {
            self.select_anomaly(k);
            self.raw_to_row();
        }
        self.enter_center(code);
    }

    fn changes_key(&mut self, code: KeyCode) {
        let changes = self.edits.changes();
        let current = self.change.min(changes.len().saturating_sub(1));
        let to = match code {
            KeyCode::Enter => Some(current),
            _ => list::step(code, Some(current), changes.len()),
        };
        if let Some((i, change)) = to.and_then(|i| Some((i, changes.get(i)?))) {
            self.change = i;
            let rec = match change {
                Change::Deleted(range) => range.start,
                Change::Edited(rec) | Change::Added(rec) => *rec,
            };
            self.selected = self.rows.row_of_record(rec as usize);
            self.sync_tree();
            self.raw_to_row();
        }
        self.enter_center(code);
    }

    /// On Enter, goes to the center, on the records if it shows none.
    fn enter_center(&mut self, code: KeyCode) {
        if code == KeyCode::Enter {
            match self.screen.view {
                View::Raw => self.focus = Panel::Raw,
                _ => self.show(Panel::List),
            }
        }
    }

    /// `m`: the matches, or back to the center once there.
    fn toggle_matches(&mut self) {
        match self.focus {
            Panel::Matches => self.focus = self.screen.view.panel(),
            _ => self.show(Panel::Matches),
        }
    }

    fn select_anomaly(&mut self, k: usize) {
        self.selected = self.rows.row_of_anomaly(k);
        self.sync_tree();
    }

    /// Keeps the tree on the node holding the selected record.
    fn sync_tree(&mut self) {
        if let Some(node) = self.current_node() {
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
                self.raw_to_row();
            }
            None => self.message = Some("No more anomalies".into()),
        }
    }

    /// `*`: searches the type of the selected record, as vim's `*` searches the
    /// word under the cursor; the match shown is the next record of that type.
    fn search_type(&mut self) {
        match self.current_record() {
            Some(r) => self.start_search(type_query(self.edits.shown(&self.index, r).id)),
            None => self.message = Some("No record selected".into()),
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
                    counts: MatchCounts::default(),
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
            (Some(d), Some(r)) if d.rec == r as usize => d.position() + 1,
            (_, Some(r)) => self.edits.shown(&self.index, r).offset,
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
            search.counts.update(&self.index, &search.hits);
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
                let hint = match search.searcher.query() {
                    // Control sequences or its encoding may hide it.
                    Query::Text { text, .. } => format!("; ptx:{text} reads text as shown"),
                    _ => String::new(),
                };
                self.message = Some(format!("No match for {}{hint}", search.input));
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
            // UTF-16BE reads in ASCII too, a dot before each letter.
            Some(afpeek_core::TextEncoding::Ascii | afpeek_core::TextEncoding::Utf16) => {
                self.text_column = TextColumn::Ascii
            }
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
            detail.go_to(hit.range.start);
        }
        if self.screen.view == View::Raw {
            self.raw.go_to_origin(hit.range.start);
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
            KeyCode::Enter => self.show(Panel::List),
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
        let typed = input.clone();
        let completes = kind == PromptKind::Search && complete::stem(&typed).is_some();
        match code {
            KeyCode::Tab | KeyCode::Down if completes => return self.complete(true),
            KeyCode::BackTab | KeyCode::Up if completes => return self.complete(false),
            // Not a type yet: take the first that fits rather than fail.
            KeyCode::Enter if completes && self.is_unknown_type(&typed) => {
                return self.complete(true);
            }
            _ => self.completion = None,
        }
        let Some((_, input)) = &mut self.prompt else {
            return;
        };
        match (code, kind) {
            (KeyCode::Char(c), PromptKind::Page) if c.is_ascii_digit() && input.len() < 12 => {
                input.push(c)
            }
            (KeyCode::Char(c), PromptKind::Offset) if c.is_ascii_hexdigit() && input.len() < 16 => {
                input.push(c.to_ascii_uppercase())
            }
            (KeyCode::Char(c), PromptKind::Search) if input.len() < 256 => input.push(c),
            (KeyCode::Char(c), PromptKind::Extract(_) | PromptKind::Save) if input.len() < 4096 => {
                input.push(c)
            }
            (KeyCode::Backspace, _) => {
                input.pop();
            }
            (KeyCode::Enter, _) => {
                let input = std::mem::take(input);
                self.prompt = None;
                match kind {
                    PromptKind::Page => self.go_to_page(input.parse().unwrap_or(0)),
                    PromptKind::Search => self.start_search(input),
                    PromptKind::Offset => self.go_to_offset(&input),
                    PromptKind::Extract(choice) => self.start_export(input, choice),
                    PromptKind::Save => self.start_save(input),
                }
            }
            (KeyCode::Esc, _) => self.prompt = None,
            _ => {}
        }
    }

    fn selected_record(&self) -> Option<u32> {
        let on_rows = matches!(self.focus, Panel::List | Panel::Anomalies);
        match self.rows.get(self.selected) {
            Row::Anomaly(_) if on_rows => None,
            _ => self.current_record(),
        }
    }

    /// Encoding of text of one byte per character: that of the hex text column.
    fn text_encoding(&self) -> TextEncoding {
        match self.text_column {
            TextColumn::Ebcdic(cp) => TextEncoding::Ebcdic(cp),
            TextColumn::Ascii => TextEncoding::Ascii,
        }
    }

    /// Changes that quitting would lose.
    fn unsaved(&self) -> usize {
        let records = match self.edits.is_unsaved() {
            true => self.edits.len(),
            false => 0,
        };
        records + self.raw.edits.changes()
    }

    /// Puts the raw cursor on the selected match, record or anomaly.
    fn raw_from_selection(&mut self) {
        self.sync_detail();
        let offset = match (self.rows_get(), &self.detail) {
            (Some(Row::Anomaly(k)), _) => self.index.anomalies[k].offset,
            (_, Some(detail)) => detail.position(),
            _ => return,
        };
        self.raw.go_to_origin(offset);
    }

    fn rows_get(&self) -> Option<Row> {
        (self.selected < self.rows.len(&self.index)).then(|| self.rows.get(self.selected))
    }

    /// Puts the raw cursor, if shown, where the selected row begins.
    fn raw_to_row(&mut self) {
        let offset = match self.rows_get() {
            Some(Row::Anomaly(k)) => self.index.anomalies[k].offset,
            Some(Row::Record(i)) => self.edits.shown(&self.index, i as u32).offset,
            None => return,
        };
        if self.screen.view == View::Raw {
            self.raw.go_to_origin(offset);
        }
    }

    fn raw_key(&mut self, code: KeyCode) {
        if self.raw.move_key(code) {
            self.select_from_raw();
        }
    }

    /// Selects the record under the raw cursor, if any.
    fn select_from_raw(&mut self) {
        let offset = self.raw.origin();
        let Some(rec) = offset.and_then(|o| self.index.at_offset(o)) else {
            return;
        };
        self.selected = self.rows.row_of_record(rec as usize);
        self.sync_tree();
        if self.raw.edits.changes() == 0 {
            self.sync_detail();
            if let (Some(detail), Some(offset)) = (&mut self.detail, offset) {
                detail.go_to(offset);
            }
        }
    }

    /// `:`: an offset in hex, in the raw view.
    fn go_to_offset(&mut self, input: &str) {
        let Ok(offset) = u64::from_str_radix(input, 16) else {
            return;
        };
        self.set_view(View::Raw);
        self.raw.go_to(offset);
        self.select_from_raw();
        if offset > self.raw.cursor() {
            let last = self.raw.cursor();
            self.message = Some(format!("The file ends at {last:X}"));
        }
    }

    /// `e` in the raw view. Not with changes to records pending: changing bytes may
    /// split the file into other records.
    fn type_raw(&mut self) {
        if !self.edits.is_empty() {
            let then = match self.edits.is_unsaved() {
                true => "w: save, u: undo",
                false => "o: open the file saved, u: undo",
            };
            self.message = Some(format!("Records were changed: not both at once ({then})"));
            return;
        }
        self.raw.typing = true;
    }

    fn undo_raw(&mut self) {
        if let Some(at) = self.raw.edits.undo() {
            self.set_view(View::Raw);
            self.raw.go_to(at);
            let left = changes_text(self.raw.edits.changes());
            self.message = Some(format!("Undone, {left} left"));
        }
    }

    /// `o`: the last file written with changes, in place of this one.
    fn open_written(&mut self) {
        let Some(path) = self.written.clone() else {
            self.message = Some("No file written yet (w: save changes)".into());
            return;
        };
        if self.unsaved() > 0 {
            self.message = Some("Changes not saved would be lost (w: save)".into());
            return;
        }
        self.reopen = Some(Reopen {
            path,
            screen: self.screen,
            cursor: self.raw.cursor(),
        });
    }

    /// `e`: the texts of a PTX, or the selected field; a PTX field other than text
    /// is taken where fields are shown as selected.
    fn edit(&mut self) {
        let Some(rec) = self.selected_record() else {
            self.message = Some("No record selected".into());
            return;
        };
        self.sync_detail();
        let in_detail = matches!(self.focus, Panel::Fields | Panel::Hex);
        let is_text =
            |p: &Part| p.role == Role::Text || p.label == "TRNDATA" || !p.children.is_empty();
        let part = self.detail.as_ref().and_then(Detail::selected_part);
        let has_text = self
            .edits
            .fragments(self.data, &self.index, rec, self.text_encoding())
            .is_ok_and(|f| !f.is_empty());
        if has_text && (!in_detail || part.is_none_or(is_text)) {
            self.open_editor();
        } else if in_detail {
            self.open_field(rec);
        } else if self.edits.is_deleted(rec) {
            self.message = Some("Cannot edit: deleted (U: restore)".into());
        } else {
            self.show(Panel::Fields);
            self.message = Some("Choose a field, then e to change it".into());
        }
    }

    fn open_field(&mut self, rec: u32) {
        let part = self.detail.as_ref().map_or(0, |d| d.selected);
        match self.edits.field(self.data, &self.index, rec, part, self.cp) {
            Ok(field) => self.field_editor = Some(FieldEditor::new(rec, part, field)),
            Err(EditError::Deleted) => {
                self.message = Some("Cannot edit: deleted (U: restore)".into());
            }
            Err(e) => self.message = Some(format!("Cannot edit: {e} (E: edit the bytes)")),
        }
    }

    fn field_key(&mut self, code: KeyCode) {
        let Some(editor) = &mut self.field_editor else {
            return;
        };
        let value = match editor.key(code) {
            field_edit::Action::None => return,
            field_edit::Action::Close => {
                self.field_editor = None;
                return;
            }
            field_edit::Action::Set(value) => value,
        };
        let (rec, part) = (editor.rec, editor.part);
        let (data, index) = (self.data, &self.index);
        match self
            .edits
            .set_field(data, index, rec, part, &value, self.cp)
        {
            Ok(changed) => {
                self.field_editor = None;
                self.redecode(0);
                if let Some(detail) = &mut self.detail {
                    detail.select(part);
                }
                let mut text = self.applied_text(changed);
                // A resource renamed may be named elsewhere.
                let in_file = !self.edits.is_added(rec);
                let names = in_file.then(|| self.index.tree.node_of(rec)).flatten();
                let begin = names.map(|n| self.index.tree.node(n).begin);
                let range = begin.filter(|&b| changed && self.edits.edited(b).is_some());
                let by = range
                    .filter(|&b| self.renamed(b))
                    .and_then(|b| self.edits.reference_to(self.data, &self.index, &(b..b + 1)));
                if let Some(by) = by {
                    let r = self.index.records[by as usize];
                    let named = acronym(r.id);
                    text = format!("Renamed, but {named} at {:X} has the old name", r.offset);
                }
                self.message = Some(text);
            }
            Err(e) => {
                if let Some(editor) = &mut self.field_editor {
                    editor.error = Some(e);
                }
            }
        }
    }

    /// Whether the element beginning at `rec` has another name than in the file.
    fn renamed(&self, rec: u32) -> bool {
        let Some(node) = self.tree().node_of(rec) else {
            return false;
        };
        self.edits.name(self.data, &self.index, node) != self.tree().node(node).name
    }

    /// The texts of the selected PTX.
    fn open_editor(&mut self) {
        let Some(rec) = self.selected_record() else {
            self.message = Some("No record selected".into());
            return;
        };
        self.sync_detail();
        let encoding = self.text_encoding();
        match self.edits.fragments(self.data, &self.index, rec, encoding) {
            Ok(fragments) if fragments.is_empty() => {
                self.message = Some("No text in this record".into());
            }
            Ok(fragments) => {
                let cursor = self.detail.as_ref().map_or(0, Detail::in_record);
                self.editor = Some(Editor::new(rec, fragments, cursor));
            }
            Err(e) => self.message = Some(format!("Cannot edit: {e}")),
        }
    }

    /// `E`: the bytes of the selected record, in the hex view.
    fn open_draft(&mut self) {
        let Some(rec) = self.selected_record() else {
            self.message = Some("No record selected".into());
            return;
        };
        match self.edits.record(self.data, &self.index, rec) {
            Ok(edited) => {
                self.sync_detail();
                self.show(Panel::Hex);
                self.draft = Some(Draft::new(rec, edited));
            }
            Err(e) => self.message = Some(format!("Cannot edit: {e}")),
        }
    }

    fn draft_key(&mut self, code: KeyCode) {
        self.sync_detail();
        let (Some(draft), Some(detail)) = (&mut self.draft, &mut self.detail) else {
            return;
        };
        let at = detail.in_record();
        match draft.key(code, at as usize, self.text_column) {
            hex_edit::Action::None => {}
            hex_edit::Action::Move => match code {
                KeyCode::Backspace => detail.hex_key(KeyCode::Left),
                // Letters are typed, or do nothing.
                KeyCode::Char(_) => {}
                code => detail.hex_key(code),
            },
            hex_edit::Action::Changed(at) => self.redecode(at as u64),
            hex_edit::Action::Cancel => {
                self.draft = None;
                self.redecode(at);
            }
            hex_edit::Action::Apply => {
                if let Some(Draft { rec, edited, .. }) = self.draft.take() {
                    let changed = self.edits.replace(self.data, &self.index, rec, edited);
                    self.redecode(at);
                    self.message = Some(self.applied_text(changed));
                }
            }
        }
    }

    /// Decodes the selected record again after a change, the cursor at `at` in it.
    fn redecode(&mut self, at: u64) {
        self.detail = None;
        self.sync_detail();
        if let Some(detail) = &mut self.detail {
            detail.go_to_byte(at);
        }
    }

    fn applied_text(&self, changed: bool) -> String {
        let anomalies = self
            .detail
            .as_ref()
            .map_or(0, |d| d.decoded.anomalies.len());
        match (changed, anomalies) {
            (false, _) => "Nothing changed".to_owned(),
            (true, 0) => "Changed (u: undo, w: save)".to_owned(),
            (true, n) => {
                let anomalies = anomalies_text(n);
                format!("Changed, with {anomalies}: Enter for details (u: undo, w: save)")
            }
        }
    }

    /// `U`: takes back what was done to the selected record, whatever was done since.
    fn restore(&mut self) {
        let rec = self.selected_record();
        let Some(range) = rec.and_then(|r| self.edits.restore(r)) else {
            // Added, and as it was then: back to the file is without it.
            if rec.is_some_and(|r| self.edits.is_added(r)) {
                self.ask_delete();
                return;
            }
            self.message = Some("This record is as in the file".into());
            return;
        };
        let at = self.detail.as_ref().map_or(0, Detail::in_record);
        self.redecode(at);
        let name = self.record_name(range.start);
        let count = match range.len() {
            1 => String::new(),
            n => format!(", {n} records"),
        };
        self.message = Some(format!("Restored {name}{count} (u: undo)"));
    }

    fn editor_key(&mut self, code: KeyCode) {
        let encoding = self.text_encoding();
        let Some(editor) = &mut self.editor else {
            return;
        };
        let (rec, n) = (editor.rec, editor.selected);
        match editor.key(code) {
            Action::None => {}
            Action::Close => self.editor = None,
            Action::Undo => {
                self.undo();
                // It may have been about another record.
                if self.current_record() == Some(rec) {
                    self.reload_editor(rec);
                } else {
                    self.editor = None;
                }
            }
            Action::Set(text) => {
                let (data, index) = (self.data, &self.index);
                match self.edits.set_text(data, index, rec, n, &text, encoding) {
                    Ok(_) => {
                        self.detail = None;
                        self.reload_editor(rec);
                    }
                    Err(e) => editor.error = Some(e),
                }
            }
        }
    }

    /// Reads the texts again after a change, staying on the same one.
    fn reload_editor(&mut self, rec: u32) {
        let encoding = self.text_encoding();
        let fragments = self.edits.fragments(self.data, &self.index, rec, encoding);
        self.editor = match (self.editor.take(), fragments) {
            (Some(editor), Ok(fragments)) if !fragments.is_empty() => Some(Editor {
                selected: editor.selected.min(fragments.len() - 1),
                fragments,
                input: None,
                ..editor
            }),
            _ => None,
        };
    }

    /// `d`: deletes the selected record, or after a confirmation the element it
    /// begins or ends.
    fn ask_delete(&mut self) {
        let Some(rec) = self.selected_record() else {
            self.message = Some("No record selected".into());
            return;
        };
        if self.edits.is_added(rec) {
            let name = self.record_name(rec);
            if let Some(count) = self.edits.remove_added(rec) {
                let count = match count {
                    1 => String::new(),
                    n => format!(", {n} records"),
                };
                self.rows_changed();
                self.message = Some(format!("Removed {name}{count} (u: undo)"));
            }
            return;
        }
        let range = match self.edits.deletion(&self.index, rec) {
            Ok(range) => range,
            Err(EditError::Deleted) => {
                self.message = Some("Already deleted (U: restore)".into());
                return;
            }
            Err(e) => {
                self.message = Some(format!("Cannot delete: {e}"));
                return;
            }
        };
        let by = self.edits.reference_to(self.data, &self.index, &range);
        if range.len() == 1 && by.is_none() {
            self.delete(range);
            return;
        }
        let name = self.record_name(range.start);
        let used = by.map_or(String::new(), |r| {
            let rec = self.index.records[r as usize];
            let page = self.tree().page_of(r);
            let page = page.map_or(String::new(), |p| format!(", page {p}"));
            let offset = rec.offset;
            format!(", still named by {} at {offset:X}{page}", acronym(rec.id))
        });
        self.confirm = Some(Confirm {
            question: format!("Delete {name}, {} records{used}?", range.len()),
            then: Then::Delete(range),
        });
    }

    fn delete(&mut self, range: std::ops::Range<u32>) {
        let name = self.record_name(range.start);
        self.edits.delete(range);
        self.rows_changed();
        self.message = Some(format!("Deleted {name} (U: restore, u: undo, w: save)"));
    }

    /// After records were added, deleted or given back: rows are others, the one
    /// selected stays if its record does.
    fn rows_changed(&mut self) {
        let rec = self.current_record();
        self.rows.update(&self.index, &self.edits);
        if let Some(rec) = rec {
            // Removed: the one it was after.
            let there =
                !self.edits.is_added(rec) || self.edits.additions_by_place().any(|(_, r)| r == rec);
            let rec = if there { rec } else { self.edits.anchor(rec) };
            let last = self.rows.len(&self.index).saturating_sub(1);
            let row = self.rows.row_of_record(rec as usize);
            // Except on an anomaly, which is no record.
            if !matches!(self.rows_get(), Some(Row::Anomaly(_))) {
                self.selected = row.min(last);
            }
        }
        self.detail = None;
    }

    /// `+`: what can be added, to the record where its fields are shown, else after
    /// it.
    fn open_adder(&mut self) {
        let Some(rec) = self.selected_record() else {
            self.message = Some("No record selected".into());
            return;
        };
        if matches!(self.focus, Panel::Fields | Panel::Hex) {
            self.sync_detail();
            let part = self.detail.as_ref().map_or(0, |d| d.selected);
            let edits = &self.edits;
            match edits.additions(self.data, &self.index, rec, part, self.cp) {
                Ok(additions) => {
                    let to = acronym(edits.shown(&self.index, rec).id);
                    self.adder = Some(Adder::parts(rec, part, to, additions));
                }
                Err(e) => self.message = Some(format!("Cannot add: {e}")),
            }
            return;
        }
        if self.edits.is_deleted(rec) {
            self.message = Some("Cannot add after a deleted record (U: restore)".into());
            return;
        }
        let container = self.edits.container(&self.index, rec);
        let additions = self.edits.record_additions(&self.index, rec);
        self.adder = Some(Adder::records(rec, container, additions));
    }

    fn adder_key(&mut self, code: KeyCode) {
        let Some(adder) = &mut self.adder else {
            return;
        };
        let (what, expected) = match adder.key(code) {
            adder::Action::None => return,
            adder::Action::Close => {
                self.adder = None;
                return;
            }
            adder::Action::Add(what, expected) => (what, expected),
        };
        let (rec, part) = (adder.rec, adder.part);
        self.adder = None;
        let name = match what {
            What::Record(id) => self.add_record(rec, id),
            What::Part(addition) => self.add_part(rec, part, addition),
        };
        self.message = Some(match name {
            Ok(name) => {
                let note = match expected {
                    Expected::Unlisted => ", not listed here by the references",
                    _ => "",
                };
                format!("Added {name}{note} (e: fill in, u: undo)")
            }
            Err(e) => format!("Cannot add: {e}"),
        });
    }

    fn add_record(&mut self, after: u32, id: SfId) -> Result<String, EditError> {
        let new = self.edits.add_record(self.data, &self.index, after, id)?;
        self.rows_changed();
        self.selected = self.rows.row_of_record(new as usize);
        self.sync_tree();
        Ok(self.record_name(new))
    }

    /// Adds a triplet or a group, and selects the first value to fill in.
    fn add_part(&mut self, rec: u32, n: usize, what: Addition) -> Result<String, EditError> {
        let (data, index, cp) = (self.data, &self.index, self.cp);
        let new = self.edits.add_part(data, index, rec, n, what, cp)?;
        let field = |n: usize| self.edits.field(data, index, rec, n, cp);
        let typed = (new..new + 12).find(|&n| {
            // A triplet's kind of name is set already.
            field(n).is_ok_and(|f| !["FQNType", "FQNFmt"].contains(&f.def.name))
        });
        self.redecode(0);
        if let Some(detail) = &mut self.detail {
            detail.select(typed.unwrap_or(new));
        }
        Ok(adder::addition_name(what))
    }

    /// `-`: removes the triplet or the group selected in the fields.
    fn remove_part(&mut self) {
        let in_detail = matches!(self.focus, Panel::Fields | Panel::Hex);
        let rec = self.selected_record().filter(|_| in_detail);
        let Some(rec) = rec else {
            self.message = Some("- removes a triplet in the fields, d a record".into());
            return;
        };
        self.sync_detail();
        let part = self.detail.as_ref().map_or(0, |d| d.selected);
        let (data, index) = (self.data, &self.index);
        let removed = self.edits.remove_part(data, index, rec, part, self.cp);
        self.message = Some(match removed {
            Ok(()) => {
                self.redecode(0);
                if let Some(detail) = &mut self.detail {
                    detail.select(part);
                }
                self.applied_text(true)
            }
            Err(e) => format!("Cannot remove: {e}"),
        });
    }

    /// `u`: undoes the last change and goes there.
    fn undo(&mut self) {
        let Some(rec) = self.edits.undo() else {
            self.message = Some("Nothing to undo".into());
            return;
        };
        self.rows_changed();
        self.selected = self.rows.row_of_record(rec as usize);
        self.sync_tree();
        self.message = Some(format!("Undone, {} left", changes_text(self.edits.len())));
    }

    /// Acronym, and name or content of a record.
    fn record_name(&self, rec: u32) -> String {
        let r = rec as usize;
        let acronym = acronym(self.edits.shown(&self.index, rec).id);
        let content = match self.edits.edited(rec) {
            Some(e) => describe(&e.bytes, std::slice::from_ref(&e.record), 0, self.cp, 30),
            None => describe(self.data, &self.index.records, r, self.cp, 30),
        };
        match content {
            Some(content) => format!("{acronym} {content}"),
            None => acronym.to_owned(),
        }
    }

    /// `w`: lists the changes and asks for a file.
    fn ask_save(&mut self) {
        if self.edits.is_empty() && self.raw.edits.changes() == 0 {
            self.message = Some("No change to save (e: edit text, d: delete)".into());
            return;
        }
        if self.export.is_some() {
            self.message = Some("Already writing a file (Esc to cancel)".into());
            return;
        }
        let path = Path::new(&self.path);
        let stem = path
            .file_stem()
            .map_or("afp".into(), |s| s.to_string_lossy());
        let extension = path
            .extension()
            .map_or("afp".into(), |s| s.to_string_lossy());
        let proposed = format!("{stem}-edited.{extension}");
        self.changes = self.changes_lines();
        self.prompt = Some((PromptKind::Save, proposed));
    }

    fn changes_lines(&self) -> Vec<Line<'static>> {
        const SHOWN: usize = 10;
        let raw = &self.raw.edits;
        if raw.changes() > 0 {
            let changes = changes_text(raw.changes());
            let (before, after) = (self.data.len(), raw.len());
            return vec![
                Line::from(format!(" {changes} to bytes ")).fg(Color::Green),
                Line::from(format!(" {before} bytes, {after} now ")),
                Line::from(" Nothing is recomputed. The file written is then opened. ")
                    .fg(Color::DarkGray),
            ];
        }
        let changes = self.edits.changes();
        let mut lines: Vec<Line> = changes
            .iter()
            .take(SHOWN)
            .map(|c| self.change_line(c))
            .collect();
        if changes.len() > SHOWN {
            lines.push(Line::from(format!(" … {} more ", changes.len() - SHOWN)));
        }
        if self.edits.breaks_index(&self.index) {
            let warning = " ! The document index gives offsets that will be wrong ";
            lines.push(Line::from(warning).fg(Color::Yellow));
        }
        lines
    }

    fn change_line(&self, change: &Change) -> Line<'static> {
        match change {
            Change::Deleted(range) => {
                let name = self.record_name(range.start);
                let count = match range.len() {
                    1 => String::new(),
                    n => format!(", {n} records"),
                };
                Line::from(format!(" - {name}{count} ")).fg(Color::Red)
            }
            Change::Edited(rec) => self.edited_line(*rec),
            Change::Added(rec) => {
                Line::from(format!(" + {} ", self.record_name(*rec))).fg(Color::Green)
            }
        }
    }

    /// A changed record, and what no longer fits in it: bytes typed in hex may break
    /// the lengths they hold.
    fn edited_line(&self, rec: u32) -> Line<'static> {
        let name = Span::from(format!(" ~ {} ", self.record_name(rec))).fg(Color::Green);
        let mut line = Line::from(name);
        let Some(edited) = self.edits.edited(rec) else {
            return line;
        };
        let original = &self.index.records[rec as usize];
        let (bytes, records, at) = self.edits.in_context(self.data, &self.index, rec, edited);
        let now = decode_in(&bytes, &records, at, self.cp).anomalies.len();
        let before = decode_in(self.data, &self.index.records, rec as usize, self.cp);
        if now > before.anomalies.len() {
            line.push_span(Span::from(format!("! {} ", anomalies_text(now))).fg(Color::Yellow));
        }
        let delimits = |id| matches!(SfType::of(id), SfType::Begin | SfType::End);
        if edited.record.id != original.id && (delimits(original.id) || delimits(edited.record.id))
        {
            let warning = "! Begin and End may no longer match ";
            line.push_span(Span::from(warning).fg(Color::Yellow));
        }
        line
    }

    fn start_save(&mut self, path: String) {
        let export = match self.raw.edits.changes() {
            0 => Export::save(&path, self.data, &self.index, &self.edits),
            _ => Export::save_raw(&path, &self.raw.edits),
        };
        match export {
            Ok(export) => self.export = Some(export),
            Err(e) => {
                self.message = Some(format!("{e:#}"));
                self.prompt = Some((PromptKind::Save, path));
            }
        }
    }

    /// `x`: what can be extracted from the selected node and those holding it.
    fn open_menu(&mut self) {
        if self.export.is_some() {
            self.message = Some("Already writing a file (Esc to cancel)".into());
            return;
        }
        let node = self.current_node();
        self.menu = node.and_then(|n| Menu::new(&self.index, n));
        if self.menu.is_none() {
            self.message = Some("Nothing to extract here".into());
        }
    }

    fn menu_key(&mut self, code: KeyCode) {
        let Some(menu) = &mut self.menu else { return };
        match code {
            KeyCode::Enter => {
                let choice = menu.current();
                let path =
                    export::proposed_path(&self.path, self.data, &self.index, choice, self.cp);
                self.menu = None;
                self.prompt = Some((PromptKind::Extract(choice), path));
            }
            KeyCode::Esc | KeyCode::Char('x' | 'q') => self.menu = None,
            code => {
                if let Some(i) = list::step(code, Some(menu.selected), menu.choices.len()) {
                    menu.selected = i;
                }
            }
        }
    }

    fn start_export(&mut self, path: String, choice: Choice) {
        match Export::new(&path, &self.index, choice, self.cp) {
            Ok(export) => self.export = Some(export),
            Err(e) => {
                // The prompt stays, to change the name.
                self.message = Some(format!("{e:#}"));
                self.prompt = Some((PromptKind::Extract(choice), path));
            }
        }
    }

    /// Writes one more slice of the extraction.
    fn advance_export(&mut self) {
        let Some(export) = &mut self.export else {
            return;
        };
        let done = export.advance(self.data, &self.index, EXPORT_BYTES);
        let Some(export) = self
            .export
            .take_if(|_| !matches!(&done, Ok(p) if !p.is_complete()))
        else {
            return;
        };
        self.message = Some(match done {
            Ok(_) => {
                if let Some(revision) = export.revision() {
                    self.edits.mark_saved(revision);
                }
                let path = export.path.to_string_lossy().into_owned();
                if export.is_raw() {
                    // Other records, perhaps: nothing known of this file holds.
                    self.reopen = Some(Reopen {
                        path: path.clone(),
                        screen: Screen {
                            view: View::Raw,
                            ..self.screen
                        },
                        cursor: self.raw.cursor(),
                    });
                }
                let note = match (export.missing_end(), export.is_save()) {
                    (true, _) => "; an End is missing, as in this file",
                    (_, true) => "; o: open it",
                    _ => "",
                };
                if export.is_save() {
                    self.written = Some(path);
                }
                let size = size_text(export.written());
                format!("Wrote {} ({size}){note}", export.path.display())
            }
            Err(e) => {
                let path = export.cancel();
                format!("Not written: {}: {e:#}", path.display())
            }
        });
    }

    /// Puts the next type fitting the `sf:` search in the prompt, or the previous one.
    fn complete(&mut self, forward: bool) {
        match &mut self.completion {
            Some(c) => c.step(forward),
            None => self.completion = Completion::new(self.candidates(), forward),
        }
        if let (Some(c), Some((_, input))) = (&self.completion, &mut self.prompt) {
            *input = type_query(c.current());
        }
    }

    /// Types fitting the `sf:` search being typed.
    fn candidates(&self) -> Vec<SfId> {
        match (&self.completion, &self.prompt) {
            (Some(c), _) => c.items.clone(),
            (None, Some((PromptKind::Search, input))) => complete::stem(input)
                .map(|stem| complete::candidates(stem, &self.index.summary.records))
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn is_unknown_type(&self, input: &str) -> bool {
        let query = Query::parse(input, &SearchOptions::default());
        matches!(query, Err(QueryError::UnknownSf(_) | QueryError::Empty))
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
        self.raw_to_row();
    }

    fn tree(&self) -> &Tree {
        &self.index.tree
    }

    /// Record of the selected row, the next one for an anomaly row.
    fn current_record(&self) -> Option<u32> {
        let last = self.index.records.len().checked_sub(1)?;
        let rec = self.rows.record_at(self.selected);
        match self.edits.is_added(rec as u32) {
            true => Some(rec as u32),
            false => Some(rec.min(last) as u32),
        }
    }

    /// The node holding the selected record, or the place it was added at.
    fn current_node(&self) -> Option<NodeId> {
        let rec = self.current_record()?;
        self.tree().node_of(self.edits.anchor(rec))
    }

    fn name(&self, node: NodeId) -> String {
        let acronym = registry::sf(self.tree().node(node).id).map_or("?", |d| d.acronym);
        match self.edits.name(self.data, &self.index, node) {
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
        if self.edits.is_deleted(n.begin) {
            return Line::from(line.to_string()).style(deleted_style());
        }
        line
    }

    fn anomaly_line(&self, k: usize, compact: bool) -> Line<'static> {
        let a = &self.index.anomalies[k];
        let width = if compact { 9 } else { 11 };
        Line::from(format!(" {:>width$X}  !! {}", a.offset, a.kind)).fg(Color::Red)
    }

    /// Where match `i` starts, the type and page of its record, and the match
    /// in its context (or the type's name, for queries matching records).
    fn match_line(&self, i: usize, compact: bool) -> Line<'static> {
        let Some(search) = &self.search else {
            return Line::default();
        };
        let Some(hit) = search.hits.get(i) else {
            return Line::default();
        };
        let width = if compact { 9 } else { 11 };
        let rec = hit.rec.map(|r| (r, self.index.records[r as usize]));
        let acronym = rec.map_or("", |(_, rec)| acronym(rec.id));
        let page = rec
            .and_then(|(r, _)| self.tree().page_of(r))
            .map_or(String::new(), |n| format!("#{n}"));
        let mut line = Line::from(vec![
            Span::from("●").fg(Color::Yellow),
            Span::from(format!("{:>width$X}  {acronym:<4} ", hit.range.start)),
            Span::from(format!("{page:<4} ")).fg(Color::DarkGray),
        ]);
        let query = search.searcher.query();
        match hit.context(self.data, &self.index, query, self.cp, MATCH_CONTEXT) {
            Some(c) => {
                line.push_span(Span::from(c.before));
                line.push_span(Span::from(c.matched).fg(Color::Yellow).bold());
                line.push_span(Span::from(c.after));
            }
            None => {
                let name = rec.map_or("between records".into(), |(_, rec)| {
                    registry::display_name(rec.id)
                });
                line.push_span(Span::from(name.into_owned()));
            }
        }
        line
    }

    /// A record in `width` columns: offset, type, and what it holds.
    fn record_line(&self, row: usize, width: u16) -> Line<'static> {
        match self.rows.get(row) {
            Row::Anomaly(k) => self.anomaly_line(k, width < COMPACT),
            Row::Record(i) => {
                let rec = &self.edits.shown(&self.index, i as u32);
                let found = self
                    .search
                    .as_ref()
                    .is_some_and(|s| !s.within(rec.offset..rec.end()).is_empty());
                let deleted = self.edits.is_deleted(i as u32);
                let added = self.edits.is_added(i as u32);
                let edited = self.edits.edited(i as u32);
                let marker = if deleted {
                    Span::from("-").fg(Color::Red).bold()
                } else if added {
                    Span::from("+").fg(Color::Green).bold()
                } else if edited.is_some() {
                    Span::from("~").fg(Color::Green).bold()
                } else if found {
                    Span::from("●").fg(Color::Yellow)
                } else {
                    Span::from(" ")
                };
                let records = &self.index.records;
                let max = width.into();
                let content = match edited {
                    Some(e) => describe(&e.bytes, std::slice::from_ref(&e.record), 0, self.cp, max),
                    None => describe(self.data, records, i, self.cp, max),
                };
                let text = record_text(rec, width, content.is_some());
                if deleted {
                    let content = content.map_or(String::new(), |c| format!("  {c}"));
                    let text = Span::from(text + &content).style(deleted_style());
                    return Line::from(vec![marker, text]);
                }
                let mut line = Line::from(vec![marker, Span::from(text)]);
                // Layout anomalies are computed for visible rows only.
                let anomalies = match added {
                    true => Vec::new(),
                    false => layout_anomalies(self.data, &self.index, i),
                };
                for a in anomalies {
                    line.push_span(Span::from(format!("  ! {}", a.kind)).fg(Color::Red));
                }
                if let Some(content) = content {
                    line.push_span(Span::from(format!("  {content}")).fg(Color::Cyan));
                }
                line
            }
        }
    }

    /// Path to the selected record and the search state, or the prompt, or a message.
    fn status(&self) -> Line<'static> {
        if let Some(confirm) = &self.confirm {
            let question = Span::from(confirm.question.clone()).bold();
            return Line::from(vec![question, Span::from("  y: yes, any other key: no")])
                .fg(Color::Yellow);
        }
        if let Some(draft) = &self.draft {
            let hint = match &draft.error {
                Some(error) => Span::from(error.clone()).fg(Color::Red),
                None => Span::from(draft.hint()).fg(Color::DarkGray),
            };
            return Line::from(vec![Span::from("EDIT  ").fg(Color::Green).bold(), hint]);
        }
        if self.screen.view == View::Raw && self.raw.typing && self.message.is_none() {
            let typing = Span::from("EDIT RAW  ").fg(Color::Green).bold();
            return Line::from(vec![
                typing,
                Span::from(self.raw.hint()).fg(Color::DarkGray),
            ]);
        }
        match &self.prompt {
            Some((PromptKind::Page, input)) => {
                return Line::from(format!("Go to page: {input}▏  (Enter, Esc)")).bold();
            }
            Some((PromptKind::Offset, input)) => {
                let prompt = format!("Go to offset: {input}▏  (hex, Enter, Esc)");
                return Line::from(prompt).bold();
            }
            Some((PromptKind::Search, input)) => {
                let hint = if complete::stem(input).is_some() {
                    "Tab ↑↓: choose a type  Enter: search  Esc: cancel"
                } else {
                    QUERY_SYNTAX
                };
                return Line::from(vec![
                    Span::from(format!("/{input}▏")).bold(),
                    Span::from(format!("  {hint}")).fg(Color::DarkGray),
                ]);
            }
            Some((kind @ (PromptKind::Extract(_) | PromptKind::Save), input)) => {
                let hint = match &self.message {
                    Some(error) => Span::from(format!("  {error}")).fg(Color::Red),
                    None => Span::from("  Enter: write  Esc: cancel").fg(Color::DarkGray),
                };
                let verb = match kind {
                    PromptKind::Save => "Save as",
                    _ => "Extract to",
                };
                let prompt = Span::from(format!("{verb}: {input}▏")).bold();
                return Line::from(vec![prompt, hint]);
            }
            None => {}
        }
        if let Some(export) = &self.export {
            let done = export.progress().ratio() * 100.0;
            let path = export.path.display();
            return Line::from(format!("Writing {path}: {done:.0}%  (Esc to cancel)"))
                .fg(Color::Yellow);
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
        let Some(node) = self.current_node() else {
            return Line::default();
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

    fn block(&self, title: impl Into<Line<'static>>, panel: Panel) -> Block<'static> {
        let block = Block::bordered().title(title);
        if self.focus == panel {
            block.border_style(Style::new().fg(Color::Cyan))
        } else {
            block
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        self.sync_detail();
        let indexing = !self.progress.is_complete();
        // On a small screen, the keys give way to what they act on.
        let keys = u16::from(frame.area().height >= 16);
        let [bar_area, main, status_area, gauge_area, keys_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(u16::from(indexing)),
            Constraint::Length(keys),
        ])
        .areas(frame.area());
        self.draw_bar(frame, bar_area);

        let areas = match self.zoom {
            true if !self.zoom_tree || !self.zooms_center() => view::Areas {
                panels: vec![(self.focus, main)],
                tabs: None,
            },
            _ => self.shown().layout(main, self.focus),
        };
        if let Some(area) = areas.tabs {
            self.draw_tabs(frame, area);
        }
        for &(panel, area) in &areas.panels {
            match panel {
                Panel::Summary => self.draw_summary(frame, area),
                Panel::Tree => self.draw_tree(frame, area),
                Panel::List => self.draw_records(frame, area),
                Panel::Raw => self.draw_raw(frame, area),
                Panel::Matches => self.draw_matches(frame, area),
                Panel::Anomalies => self.draw_anomalies(frame, area),
                Panel::Changes => self.draw_changes_tab(frame, area),
                Panel::Fields | Panel::Hex => {}
            }
        }
        let area_of = |panel| areas.panels.iter().find(|a| a.0 == panel).map(|a| a.1);
        let (hex, fields) = (area_of(Panel::Hex), area_of(Panel::Fields));
        if hex.is_some() || fields.is_some() {
            self.draw_detail(frame, hex, fields);
        }
        frame.render_widget(self.status(), status_area);
        if keys > 0 {
            frame.render_widget(self.keys_line(), keys_area);
        }

        if indexing {
            let ratio = self.progress.ratio();
            let gauge = Gauge::default()
                .ratio(ratio)
                .label(format!("Indexing {:.0}%", ratio * 100.0));
            frame.render_widget(gauge, gauge_area);
        }
        let completes = matches!(&self.prompt,
            Some((PromptKind::Search, input)) if complete::stem(input).is_some());
        if completes {
            let selected = self.completion.as_ref().map(|c| c.selected);
            let records = &self.index.summary.records;
            complete::draw(frame, main, &self.candidates(), selected, records);
        }
        if let Some(menu) = &self.menu {
            self.draw_menu(frame, main, menu);
        }
        if let Some(editor) = &self.editor {
            let offset = self.edits.shown(&self.index, editor.rec).offset;
            let texts = editor.fragments.len();
            let encoding = self.text_column.name();
            let title = format!(" Text of PTX at {offset:X} — {texts} pieces, {encoding} ");
            editor.draw(frame, main, title);
        }
        if let Some(editor) = &self.field_editor {
            editor.draw(frame, main);
        }
        if let Some(adder) = &self.adder {
            adder.draw(frame, main);
        }
        if matches!(self.prompt, Some((PromptKind::Save, _))) {
            self.draw_changes(frame, main);
        }
        if self.info
            && let Some(detail) = &mut self.detail
        {
            let [popup] = Layout::horizontal([Constraint::Max(76)])
                .flex(Flex::Center)
                .areas(main);
            let [popup] = Layout::vertical([Constraint::Max(14)])
                .flex(Flex::Center)
                .areas(popup);
            let block = Block::bordered()
                .title(" Info ")
                .title_bottom(" any key to close ")
                .border_style(Style::new().fg(Color::Cyan));
            frame.render_widget(Clear, popup);
            detail.draw_info(frame, popup, block);
        }
        if let Some(palette) = &self.palette {
            palette.draw(frame, main);
        }
        if self.help {
            self.draw_help(frame, main);
        }
    }

    /// The tabs of the bottom panel, with how much they hold.
    fn draw_tabs(&self, frame: &mut Frame, area: Rect) {
        let matches = self.search.as_ref().map(|s| (s.hits.len(), s));
        let count = |tab| match tab {
            Tab::Details => String::new(),
            // Partial while the search runs, truncated at the maximum.
            Tab::Matches => match matches {
                Some((n, s)) if n >= s.max => format!(" {n}+"),
                Some((n, s)) if !s.is_complete() => format!(" {n}…"),
                Some((n, _)) => format!(" {n}"),
                None => " 0".to_owned(),
            },
            Tab::Anomalies => format!(" {}", self.index.anomalies.len()),
            Tab::Changes => format!(" {}", self.edits.len() + self.raw.edits.changes()),
        };
        let inside = self.screen.tab.panels().contains(&self.focus);
        let mut line = Line::default();
        for tab in Tab::ALL {
            let label = Span::from(format!(" {}{} ", tab.name(), count(tab)));
            line.push_span(match tab == self.screen.tab {
                true if inside => label.fg(Color::Black).bg(Color::Cyan).bold(),
                true => label.bold().underlined(),
                false => label.fg(Color::DarkGray),
            });
        }
        frame.render_widget(line, area);
    }

    /// The most useful keys where the focus is; nothing while typing, which says its
    /// own.
    fn keys_line(&self) -> Line<'static> {
        let typing = self.prompt.is_some()
            || self.confirm.is_some()
            || self.draft.is_some()
            || self.editor.is_some()
            || self.field_editor.is_some()
            || self.adder.is_some()
            || self.menu.is_some()
            || (self.screen.view == View::Raw && self.raw.typing);
        if typing {
            return Line::default();
        }
        let keys: &[(&str, &str)] = match self.focus {
            Panel::Tree => &[
                ("Enter", "records"),
                ("←→", "fold"),
                ("x", "extract"),
                ("+", "add"),
                ("T", "hide"),
            ],
            Panel::Summary => &[
                ("Enter", "records"),
                ("/", "search"),
                ("p", "page"),
                ("T", "tree"),
            ],
            Panel::List => &[
                ("Enter", "details"),
                ("e", "edit"),
                ("d", "delete"),
                ("+", "add"),
                ("/", "search"),
            ],
            Panel::Raw => &[
                ("e", "type"),
                (":", "offset"),
                ("t", "text"),
                ("Esc", "records"),
            ],
            Panel::Fields => &[
                ("Enter", "info"),
                ("e", "edit"),
                ("+-", "triplets"),
                ("Esc", "back"),
            ],
            Panel::Hex => &[
                ("E", "edit bytes"),
                ("t", "text"),
                ("b", "boxes"),
                ("Esc", "back"),
            ],
            Panel::Matches => &[
                ("Enter", "go"),
                ("/", "search"),
                ("[]", "tabs"),
                ("Esc", "back"),
            ],
            Panel::Anomalies => &[("Enter", "go"), ("[]", "tabs"), ("Esc", "back")],
            Panel::Changes => &[
                ("Enter", "go"),
                ("U", "restore"),
                ("u", "undo"),
                ("w", "save"),
                ("[]", "tabs"),
            ],
        };
        // First, for it to show on any width.
        let first = [("Space", "commands")];
        let last = [("Tab", "panel"), ("?", "keys")];
        let mut line = Line::default();
        for (key, what) in first.iter().chain(keys).chain(&last) {
            line.push_span(Span::from(format!(" {key} ")).fg(Color::Cyan));
            line.push_span(Span::from(format!("{what} ")).fg(Color::DarkGray));
        }
        line
    }

    /// What the center can show, highlighted, and the file.
    fn draw_bar(&self, frame: &mut Frame, area: Rect) {
        let mut views = Line::default();
        for view in View::ALL {
            let label = Span::from(format!(" {} {} ", view.number(), view.title()));
            views.push_span(if view == self.screen.view {
                label.fg(Color::Black).bg(Color::Cyan).bold()
            } else {
                label.fg(Color::DarkGray)
            });
        }
        let zoom = if self.zoom { "zoom (Esc)  " } else { "" };
        let mut file = Line::from(zoom).right_aligned();
        if !self.edits.is_empty() {
            let changes = changes_text(self.edits.len());
            let text = match self.edits.is_unsaved() {
                true => format!("{changes}, w: save  "),
                false => format!("{changes}, saved  "),
            };
            file.push_span(Span::from(text).fg(Color::Green).bold());
        }
        if self.raw.edits.changes() > 0 {
            let changes = changes_text(self.raw.edits.changes());
            let text = format!("{changes} to bytes, w: save  ");
            file.push_span(Span::from(text).fg(Color::Green).bold());
        }
        file.push_span(Span::from(format!("{}  ?: keys ", self.path)));
        let width = u16::try_from(file.width()).unwrap_or(u16::MAX);
        let [left, right] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(width)]).areas(area);
        frame.render_widget(views, left);
        frame.render_widget(file.fg(Color::DarkGray), right);
    }

    fn draw_raw(&mut self, frame: &mut Frame, area: Rect) {
        let typing = if self.raw.typing { " — editing" } else { "" };
        let (at, column) = (self.raw.cursor(), self.text_column.name());
        let title = format!(" Raw — {column} — {at:X}{typing} ");
        let block = self.block(title, Panel::Raw);
        let search = self.search.as_ref();
        let hits = |range: std::ops::Range<u64>| match search {
            // With some margin, for a match begun before the first row.
            Some(s) => s
                .within(range.start.saturating_sub(256)..range.end)
                .iter()
                .map(|h| h.range.clone())
                .collect(),
            None => Vec::new(),
        };
        let shown = raw_view::Shown {
            data: self.data,
            index: &self.index,
            indexed: self.progress.done,
            column: self.text_column,
            hits: &hits,
        };
        self.raw.draw(frame, area, block, &shown);
    }

    /// What the file holds, as far as it is indexed.
    fn draw_summary(&mut self, frame: &mut Frame, area: Rect) {
        let elapsed = self.indexed_in.unwrap_or_else(|| self.started.elapsed());
        let mut lines = vec![
            summary_row("File", self.path.clone()),
            summary_row("Size", size_text(self.data.len() as u64)),
            summary_row("Envelope", self.envelope.name().to_owned()),
        ];
        lines.extend(loading_lines(self.progress, elapsed));
        lines.extend(summary_lines(&self.index.summary));
        let block = self.block(" Summary ".to_owned(), Panel::Summary);
        let text = Paragraph::new(lines).wrap(Wrap { trim: false });
        self.summary_scroll.render(frame, area, block, text);
    }

    /// Above the save prompt.
    fn draw_changes(&self, frame: &mut Frame, area: Rect) {
        let width = self.changes.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
        let height = (self.changes.len() as u16 + 2).min(area.height);
        let popup = Rect {
            x: area.x,
            y: area.bottom() - height,
            width: width.max(24).min(area.width),
            height,
        };
        let block = Block::bordered()
            .title(" Changes ")
            .border_style(Style::new().fg(Color::Cyan));
        frame.render_widget(Clear, popup);
        frame.render_widget(Paragraph::new(self.changes.clone()).block(block), popup);
    }

    fn draw_menu(&self, frame: &mut Frame, area: Rect, menu: &Menu) {
        let lines: Vec<Line> = menu
            .choices
            .iter()
            .enumerate()
            .map(|(i, &(node, format))| {
                // Named once per node.
                let first = i == 0 || menu.choices[i - 1].0 != node;
                let name = if first {
                    self.name(node)
                } else {
                    String::new()
                };
                let extension = format.extension(self.data, &self.index, node);
                Line::from(vec![
                    Span::from(format!(" {name:<14}")).bold(),
                    Span::from(format!("{} ", export::describe(format, extension))),
                ])
            })
            .collect();
        let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
        let height = (lines.len() as u16 + 2).min(area.height);
        let [popup] = Layout::horizontal([Constraint::Length(width)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Length(height)])
            .flex(Flex::Center)
            .areas(popup);
        let list = List::new(lines)
            .block(
                Block::bordered()
                    .title(match self.edits.is_empty() {
                        true => " Extract ",
                        false => " Extract — from the file, without the changes ",
                    })
                    .title_bottom(" Enter: choose  Esc: cancel ")
                    .border_style(Style::new().fg(Color::Cyan)),
            )
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        frame.render_widget(Clear, popup);
        let mut state = ListState::default().with_selected(Some(menu.selected));
        frame.render_stateful_widget(list, popup, &mut state);
    }

    fn draw_help(&mut self, frame: &mut Frame, area: Rect) {
        let lines = help_lines(&self.screen.panels());
        let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 4;
        let height = lines.len() as u16 + 2;
        let [popup] = Layout::horizontal([Constraint::Length(width)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Length(height)])
            .flex(Flex::Center)
            .areas(popup);
        let block = Block::bordered()
            .title(" Keys ")
            .title_bottom(" any key to close ")
            .border_style(Style::new().fg(Color::Cyan));
        frame.render_widget(Clear, popup);
        let text = Paragraph::new(lines);
        self.help_scroll.render(frame, popup, block, text);
    }

    fn draw_detail(
        &mut self,
        frame: &mut Frame,
        hex_area: Option<Rect>,
        fields_area: Option<Rect>,
    ) {
        let column = self.text_column.name();
        let hex_title = match &self.draft {
            Some(d) if d.text => format!(" Hex — editing the {column} text "),
            Some(_) => format!(" Hex — {column} — editing "),
            None => format!(" Hex — {column} "),
        };
        let hex_block = self.block(hex_title, Panel::Hex);
        let fields_title = match self
            .detail
            .as_ref()
            .map(|d| self.edits.shown(&self.index, d.rec as u32))
        {
            Some(r) if r.is_line_data() => " Fields — Line data ".to_owned(),
            Some(r) => format!(" Fields — {} ", registry::display_name(r.id)),
            None => " Fields ".to_owned(),
        };
        let mut fields_block = self.block(fields_title, Panel::Fields);
        // The info popup has them all.
        let anomalies = self.detail.as_ref().map(|d| &d.decoded.anomalies[..]);
        if let Some([first, others @ ..]) = anomalies {
            let more = match others.len() {
                0 => String::new(),
                n => format!(" (+{n})"),
            };
            let text = Line::from(format!(" ! {}{more} ", first.kind)).fg(Color::Red);
            fields_block = fields_block.title_bottom(text);
        }
        let Some(detail) = &mut self.detail else {
            for (area, block) in [(hex_area, hex_block), (fields_area, fields_block)] {
                if let Some(area) = area {
                    frame.render_widget(block, area);
                }
            }
            return;
        };
        detail.hits = self.search.as_ref().map_or_else(Vec::new, |s| {
            // Matches are in the file: not in a record changed since.
            if self.edits.edited(detail.rec as u32).is_some() {
                return Vec::new();
            }
            let rec = &self.index.records[detail.rec];
            s.within(rec.offset..rec.end())
                .iter()
                .map(|h| h.range.clone())
                .collect()
        });
        if let Some(area) = hex_area {
            detail.draw_hex(
                frame,
                area,
                hex_block,
                self.data,
                self.text_column,
                self.boxes,
            );
        }
        if let Some(area) = fields_area {
            detail.draw_parts(frame, area, fields_block);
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
        let title = format!(" Tree — {} pages ", self.tree().pages().len());
        // Counting visible rows would walk the tree: arrows only.
        let tree = self.tree();
        let up = nodes
            .first()
            .is_some_and(|&n| self.tree_view.prev(tree, n).is_some());
        let down = nodes
            .last()
            .is_some_and(|&n| self.tree_view.next(tree, n).is_some());
        let block = scroll_arrows(self.block(title, Panel::Tree), up, down);
        let list = List::new(items)
            .block(block)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        frame.render_stateful_widget(
            list,
            area,
            &mut ListState::default().with_selected(selected),
        );
    }

    /// Visible lines only: the index may hold millions of records.
    fn draw_records(&mut self, frame: &mut Frame, area: Rect) {
        let title = format!(" Records {} ", self.index.records.len());
        let block = self.block(title, Panel::List);
        let rows = list::Rows {
            len: self.rows.len(&self.index),
            selected: Some(self.selected),
            line: |row| self.record_line(row, area.width),
            header: None,
            empty: " No records yet",
        };
        self.top = list::draw(frame, area, block, self.top, rows);
    }

    fn draw_matches(&mut self, frame: &mut Frame, area: Rect) {
        let search = self.search.as_ref();
        let title = search.map_or(" Matches ".to_owned(), |s| format!(" /{} ", s.input));
        let block = self.block(title, Panel::Matches);
        let empty = match search {
            None => " No search: / to start one",
            Some(s) if s.is_complete() => " No match",
            Some(_) => " Searching…",
        };
        let header = search.filter(|s| !s.hits.is_empty()).map(|s| {
            let mut types: Vec<String> = s
                .counts
                .most_first()
                .into_iter()
                .map(|(id, n)| format!("{n} {}", type_label(id)))
                .collect();
            if s.counts.outside > 0 {
                types.push(format!("{} outside records", s.counts.outside));
            }
            Line::from(format!(" {}", types.join(", ")))
        });
        let rows = list::Rows {
            len: search.map_or(0, |s| s.hits.len()),
            selected: search.and_then(|s| s.current),
            line: |i| self.match_line(i, area.width < COMPACT),
            header,
            empty,
        };
        self.matches_top = list::draw(frame, area, block, self.matches_top, rows);
    }

    fn draw_anomalies(&mut self, frame: &mut Frame, area: Rect) {
        let block = self.block(" Anomalies of the structure ", Panel::Anomalies);
        let kinds: Vec<String> = self
            .index
            .summary
            .anomalies
            .iter()
            .map(|(kind, n)| format!("{n} {kind}"))
            .collect();
        let rows = list::Rows {
            len: self.index.anomalies.len(),
            selected: self.rows.anomaly_up_to(self.selected),
            line: |k| self.anomaly_line(k, area.width < COMPACT),
            header: (!kinds.is_empty()).then(|| Line::from(format!(" {}", kinds.join(", ")))),
            empty: " No anomalies in the index",
        };
        self.anomalies_top = list::draw(frame, area, block, self.anomalies_top, rows);
    }

    fn draw_changes_tab(&mut self, frame: &mut Frame, area: Rect) {
        let block = self.block(" Changes to save ", Panel::Changes);
        let changes = self.edits.changes();
        self.change = self.change.min(changes.len().saturating_sub(1));
        let empty = match self.raw.edits.changes() {
            0 => " No change (e: edit, d: delete, +: add)",
            _ => " Bytes changed in Raw (w: save, u: undo)",
        };
        let rows = list::Rows {
            len: changes.len(),
            selected: (!changes.is_empty()).then_some(self.change),
            line: |i| self.change_line(&changes[i]),
            header: None,
            empty,
        };
        self.changes_top = list::draw(frame, area, block, self.changes_top, rows);
    }
}

/// Keys of the `?` popup: those valid anywhere, then those of the panels shown.
fn help_lines(panels: &[Panel]) -> Vec<Line<'static>> {
    const GLOBAL: [(&str, &str); 24] = [
        ("Space", "commands by name"),
        ("1 2 3", "center: Summary, Records, Raw"),
        ("T i", "show or hide the tree, the bottom panel"),
        ("[ ]", "bottom tabs: Details, Matches, Anomalies, Changes"),
        ("Tab S-Tab", "next, previous panel"),
        ("Enter", "records, then details, then info on a field"),
        ("Esc", "back to the center, then hide the bottom panel"),
        ("z", "zoom the panel (Esc to leave)"),
        ("/", "search; Tab completes sf: types"),
        ("*", "search the selected record's type"),
        ("n N", "next, previous match"),
        ("m", "to the matches, and back"),
        ("a A", "next, previous anomaly"),
        ("p :", "go to a page, to an offset"),
        ("x", "extract a page, a resource, text…"),
        ("e E", "edit a PTX's text or a field, edit bytes"),
        ("d U", "delete a record, restore it as in the file"),
        ("+ -", "add a record or a triplet, remove a triplet"),
        ("u w", "undo the last change, save to a new file"),
        ("o", "open the file saved"),
        ("t", "hex text: EBCDIC, ASCII"),
        ("b", "hex: show, hide the boxes"),
        ("?", "these keys"),
        ("q", "quit"),
    ];
    let key = |k: &str, what: &str| Line::from(format!("  {k:<11}{what}"));
    let mut lines: Vec<Line> = GLOBAL.iter().map(|&(k, w)| key(k, w)).collect();
    for &panel in panels {
        lines.push(Line::from(format!(" {}", panel.name())).bold());
        let keys: &[(&str, &str)] = match panel {
            Panel::Tree => &[
                ("↑↓ j k", "move; g G: first, last"),
                ("→ l ← h", "unfold, fold or go to parent"),
            ],
            Panel::Hex => &[("←→↑↓ hjkl", "cursor; PgUp PgDn, g G")],
            Panel::Raw => &[
                ("←→↑↓ hjkl", "cursor; PgUp PgDn, g G"),
                ("e", "type bytes anywhere, nothing is recomputed"),
            ],
            Panel::Summary => &[("↑↓ j k", "scroll; PgUp PgDn, g G")],
            _ => &[("↑↓ j k", "move; PgUp PgDn, g G")],
        };
        lines.extend(keys.iter().map(|&(k, w)| key(k, w)));
    }
    lines
}

/// `sf:` query for records of type `id`: its acronym when it names `id` back,
/// else its hex ID (unregistered types, line data).
fn type_query(id: SfId) -> String {
    let acronym = registry::sf(id)
        .map(|d| d.acronym)
        .filter(|a| registry::sf_by_acronym(a).is_some_and(|d| d.id == id));
    match acronym {
        Some(a) => format!("sf:{a}"),
        None => format!("sf:{id}"),
    }
}

/// A record or node to be removed, readable where strikethrough does not show.
fn deleted_style() -> Style {
    Style::new()
        .fg(Color::DarkGray)
        .add_modifier(Modifier::CROSSED_OUT)
}

fn anomalies_text(n: usize) -> String {
    match n {
        1 => "1 anomaly".to_owned(),
        n => format!("{n} anomalies"),
    }
}

fn changes_text(n: usize) -> String {
    match n {
        1 => "1 change".to_owned(),
        n => format!("{n} changes"),
    }
}

fn summary_row(name: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::from(format!(" {name:<12}")).bold(),
        Span::from(value),
    ])
}

/// Indexing state: done, throughput and time left, or how long it took.
fn loading_lines(progress: Progress, elapsed: Duration) -> Vec<Line<'static>> {
    let secs = elapsed.as_secs_f64();
    let rate = (secs > 0.0).then(|| progress.done as f64 / secs);
    let rate_text = rate.map_or("…".to_owned(), |r| format!("{}/s", size_text(r as u64)));
    if progress.is_complete() {
        let took = format!("{}, {rate_text}", duration_text(secs));
        return vec![summary_row("Indexed", took)];
    }
    let done = format!(
        "{:.0}% of {}",
        progress.ratio() * 100.0,
        size_text(progress.total)
    );
    let left = rate.filter(|&r| r > 0.0).map_or("…".to_owned(), |r| {
        duration_text((progress.total - progress.done) as f64 / r)
    });
    // Indented less than the values, to fit a narrow panel.
    [
        summary_row("Indexing", done),
        Line::from(format!("   {rate_text}, {left} left")),
    ]
    .into_iter()
    .map(|l| l.fg(Color::Yellow))
    .collect()
}

/// Counts of the summary: structure, then sections listing their types.
fn summary_lines(summary: &Summary) -> Vec<Line<'static>> {
    let count = |name: &str, n: u64| summary_row(name, n.to_string());
    let mut lines = vec![
        Line::default(),
        count("Documents", summary.documents()),
        count("Page groups", summary.page_groups()),
        count("Pages", summary.pages()),
        count("Records", summary.records.total()),
    ];
    let line_data = summary.records.get(SfId::LINE_DATA);
    if line_data > 0 {
        lines.push(count("Line data", line_data));
    }
    let by_id = |counts: &afpeek_core::Counts<SfId>| -> Vec<(String, u64)> {
        counts
            .iter()
            .map(|(id, n)| {
                let acronym = registry::sf(id).map_or("?", |d| d.acronym);
                let name = registry::display_name(id);
                let name = name.strip_prefix("Begin ").unwrap_or(&name);
                (format!("{acronym:<4} {name}"), n)
            })
            .collect()
    };
    let sections = [
        ("Resources", "inline", by_id(&summary.resources)),
        ("References", "Map, Include", by_id(&summary.references())),
        (
            "Anomalies",
            "",
            summary
                .anomalies
                .iter()
                .map(|(kind, n)| (kind.to_owned(), n))
                .collect(),
        ),
    ];
    for (title, note, rows) in sections {
        lines.push(Line::default());
        let total: u64 = rows.iter().map(|(_, n)| n).sum();
        let mut head = summary_row(title, total.to_string());
        if !note.is_empty() {
            head.push_span(Span::from(format!("  {note}")).fg(Color::DarkGray));
        }
        if title == "Anomalies" && total > 0 {
            head = head.fg(Color::Red);
        }
        lines.push(head);
        for (name, n) in rows {
            lines.push(Line::from(format!(" {n:>6}  {name}")));
        }
    }
    lines
}

/// `0.4 s`, `12 s`, `3 min 20 s`, `1 h 5 min`.
fn duration_text(secs: f64) -> String {
    if secs < 10.0 {
        return format!("{secs:.1} s");
    }
    let s = secs.round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    let mut size = bytes as f64;
    let mut unit = "bytes";
    for u in UNITS {
        if size < 1024.0 {
            break;
        }
        size /= 1024.0;
        unit = u;
    }
    if unit == "bytes" {
        format!("{bytes} bytes")
    } else {
        format!("{size:.1} {unit}")
    }
}

/// `LIN` for line data, `?` for an unregistered type.
fn acronym(id: SfId) -> &'static str {
    if id == SfId::LINE_DATA {
        return "LIN";
    }
    registry::sf(id).map_or("?", |d| d.acronym)
}

/// The acronym, or the hex ID of an unregistered type.
fn type_label(id: SfId) -> String {
    match acronym(id) {
        "?" => id.to_string(),
        a => a.to_owned(),
    }
}

/// Offset and type of a record in a list `width` wide, its content following if
/// `has_content`: the type's name gives way to it when there is no room for both.
fn record_text(r: &Record, width: u16, has_content: bool) -> String {
    let acronym = acronym(r.id);
    let name = registry::display_name(r.id);
    if width < 50 && has_content {
        return format!("{:>9X}  {acronym:<3}", r.offset);
    }
    if width < COMPACT {
        return format!("{:>9X}  {acronym:<4} {name}", r.offset);
    }
    let id = if width < 110 {
        String::new()
    } else {
        format!("{}  ", r.id)
    };
    format!(
        "{:>11X}  {id}{acronym:<6} len={:<5}  {name:<30}",
        r.offset, r.length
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
        app_with(data)
    }

    fn app_with(data: &[u8]) -> App<'_> {
        let envelope = envelope::detect(data);
        let mut app = App::new("sample.afp".into(), data, envelope, Config::default());
        app.index = Index::build_with(data, envelope);
        app.rows.update(&app.index, &app.edits);
        app.progress.done = app.progress.total;
        // Most tests look at a decoded record.
        app.screen.tree = false;
        app.show(Panel::Fields);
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
        app.screen.tree = true;
        app.set_view(View::Records);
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
        app.set_view(View::Records);
        app.focus = Panel::Tree;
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
        app.focus = Panel::List;
        app.list_key(KeyCode::Char('g'));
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

    /// The info popup's text for the selected field.
    fn sheet(app: &App) -> String {
        let lines = detail(app).info();
        lines.iter().map(|l| format!("{l}\n")).collect()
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
        assert!(screen.contains("┌ Fields — Begin Document ─"));
        assert!(screen.contains("C2FE1  5A 00 18 D3 A8 A8 00 00 00 C4 D6 C3 F0 F0 F0 F0"));
        assert!(screen.contains("└┘ └SFL┘ └SFType┘ └┘ └Res┘ └DocName─"));
        assert!(screen.contains("│DocName  \"DOC00001\""));
        assert!(screen.contains("│  GCSGID  X'FFFF' All characters in the "));
        // The info sheet describes the selected field.
        assert!(sheet(&app).contains("Offset 0–7, CHAR, mandatory"));
        assert!(sheet(&app).contains("MO:DCA Reference, p. 138"));
    }

    #[test]
    fn cursor_and_selected_part_follow_each_other() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "MCF");
        app.focus = Panel::Fields;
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
        app.focus = Panel::Hex;
        for _ in 0..4 {
            app.key(KeyCode::Right);
        }
        assert_eq!(detail(&app).selected_part().unwrap().label, "FQName");
        app.key(KeyCode::Left);
        assert_eq!(detail(&app).selected_part().unwrap().label, "FQNFmt");
        assert!(sheet(&app).contains("Specifies the GID format"));
        assert!(sheet(&app).contains("MO:DCA Reference, p. 365"));
    }

    #[test]
    fn hex_view_scrolls_to_the_cursor() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "OCD");
        app.focus = Panel::Hex;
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
        app.focus = Panel::Hex;
        app.key(KeyCode::Down);
        assert_eq!(detail(&app).cursor, start + 9 + 24);
    }

    #[test]
    fn tab_cycles_through_the_panels_shown() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        let round = |app: &mut App| {
            let first = app.focus;
            let mut seen = vec![first];
            loop {
                app.handle_key(KeyCode::Tab);
                if app.focus == first {
                    return seen;
                }
                seen.push(app.focus);
            }
        };
        assert_eq!(round(&mut app), [Panel::List, Panel::Fields, Panel::Hex]);
        keys(&mut app, "T");
        assert_eq!(app.focus, Panel::Tree);
        let all = [Panel::Tree, Panel::List, Panel::Fields, Panel::Hex];
        assert_eq!(round(&mut app), all);
        app.handle_key(KeyCode::BackTab);
        assert_eq!(app.focus, Panel::Hex);
    }

    #[test]
    fn enter_goes_into_details_and_esc_back() {
        let file = sample();
        let mut app = app(file.bytes());
        app.screen.bottom = false;
        app.set_view(View::Summary);
        // Summary → records → details → info.
        app.handle_key(KeyCode::Enter);
        assert_eq!((app.screen.view, app.focus), (View::Records, Panel::List));
        app.handle_key(KeyCode::Enter);
        assert_eq!((app.screen.bottom, app.focus), (true, Panel::Fields));
        app.handle_key(KeyCode::Enter);
        assert!(app.info);
        // Back: the popup, to the center, then the panel goes.
        app.handle_key(KeyCode::Esc);
        assert_eq!((app.info, app.focus), (false, Panel::Fields));
        app.handle_key(KeyCode::Esc);
        assert_eq!((app.screen.bottom, app.focus), (true, Panel::List));
        app.handle_key(KeyCode::Esc);
        assert!(!app.screen.bottom);
        // Esc does not quit.
        assert!(app.handle_key(KeyCode::Esc));
        assert_eq!(app.screen.view, View::Records);
        assert!(!app.handle_key(KeyCode::Char('q')));
    }

    #[test]
    fn tree_and_bottom_panel_show_on_demand() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        let titles = |app: &mut App| {
            let screen = screen(app);
            let all = [
                "Tree",
                "Summary",
                "Records",
                "Raw",
                "Fields",
                "Hex",
                "Changes to",
            ];
            all.into_iter()
                .filter(|t| screen.contains(&format!("┌ {t}")))
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&mut app), ["Records", "Fields", "Hex"]);
        keys(&mut app, "i");
        assert_eq!(titles(&mut app), ["Records"]);
        keys(&mut app, "T");
        assert_eq!(titles(&mut app), ["Tree", "Records"]);
        // Hidden with the focus: back to the center.
        keys(&mut app, "T");
        assert_eq!(app.focus, Panel::List);
        // Brackets show it, on the tab it was left on, then the others.
        keys(&mut app, "]");
        assert_eq!(titles(&mut app), ["Records", "Fields", "Hex"]);
        assert_eq!(app.focus, Panel::List, "the focus stays in the center");
        keys(&mut app, "[");
        assert_eq!(titles(&mut app), ["Records", "Changes to"]);
        // The summary is about no record: no details there.
        keys(&mut app, "]1");
        assert_eq!(app.screen.tab, Tab::Details);
        assert_eq!(titles(&mut app), ["Summary"]);
        keys(&mut app, "3");
        assert_eq!(titles(&mut app), ["Raw", "Fields", "Hex"]);
    }

    #[test]
    fn commands_run_by_name() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        keys(&mut app, " ");
        let shown = screen_sized(&mut app, 80, 24);
        assert!(shown.contains("Commands — ▏"), "{shown}");
        keys(&mut app, "bottom");
        let shown = screen_sized(&mut app, 80, 24);
        assert!(shown.contains("Show or hide the bottom panel"), "{shown}");
        app.handle_key(KeyCode::Enter);
        assert!(app.palette.is_none() && !app.screen.bottom);
        keys(&mut app, " show the anom");
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.focus, Panel::Anomalies);
        // On what has the focus, as its key would.
        app.set_view(View::Records);
        select(&mut app, "NOP");
        keys(&mut app, " delete");
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.edits.len(), 1);
        keys(&mut app, " undo");
        app.handle_key(KeyCode::Enter);
        assert!(app.edits.is_empty());
        keys(&mut app, " quit");
        assert!(!app.handle_key(KeyCode::Enter));
    }

    #[test]
    fn keys_follow_the_focus() {
        let file = sample();
        let mut app = app(file.bytes());
        let last = |app: &mut App| {
            let shown = screen_sized(app, 80, 24);
            shown.lines().last().unwrap_or_default().to_owned()
        };
        assert!(last(&mut app).starts_with(" Space commands  Enter info  e edit"));
        app.set_view(View::Records);
        assert!(last(&mut app).starts_with(" Space commands  Enter details"));
        // While typing, the line above says what to do.
        keys(&mut app, "/");
        assert_eq!(last(&mut app), "");
    }

    #[test]
    fn bar_names_the_center_and_the_file() {
        let file = sample();
        let mut app = app(file.bytes());
        let screen = screen(&mut app);
        let bar = screen.lines().next().unwrap();
        assert!(bar.starts_with(" 1 Summary  2 Records  3 Raw"), "{bar}");
        assert!(bar.ends_with("sample.afp  ?: keys"), "{bar}");
    }

    #[test]
    fn sizes_and_narrow_records() {
        let file = sample();
        let mut app = app(file.bytes());
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(3 << 30), "3.0 GiB");
        // Beside the tree, records are narrow: acronym and name stay visible.
        app.show(Panel::Tree);
        let shown = screen_sized(&mut app, 80, 24);
        assert!(
            shown.contains("│         0  BRG  Begin Resource Group  RG000"),
            "{shown}"
        );
    }

    #[test]
    fn zoom_shows_the_focused_panel_alone() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "MCF");
        app.focus = Panel::Hex;
        app.handle_key(KeyCode::Char('z'));
        let screen = screen_sized(&mut app, 200, 45);
        assert!(screen.contains("zoom (Esc)"));
        assert!(!screen.contains("┌ Records"));
        // The whole width: 40 bytes per row instead of 24.
        let start = app.index.records[detail(&app).rec].offset;
        assert!(
            screen.contains(&format!("{:>10X}  ", start + 40)),
            "{screen}"
        );
        app.handle_key(KeyCode::Esc);
        assert!(!app.zoom);
        assert_eq!(app.focus, Panel::Hex);
    }

    #[test]
    fn panels_show_from_the_zoom() {
        let file = sample();
        let mut app = app(file.bytes());
        let titles = |app: &mut App| {
            let screen = screen(app);
            let all = ["Tree", "Summary", "Records", "Raw", "Fields", "Hex", "/"];
            all.into_iter()
                .filter(|t| screen.contains(&format!("┌ {t}")))
                .collect::<Vec<_>>()
        };
        // The tree being shown without the zoom, or not.
        for tree in [true, false] {
            app.screen.tree = tree;
            app.screen.bottom = true;
            app.set_view(View::Records);
            keys(&mut app, "z");
            assert_eq!(titles(&mut app), ["Records"]);
            // Beside the records, still without the details.
            keys(&mut app, "T");
            assert_eq!(titles(&mut app), ["Tree", "Records"]);
            assert_eq!(app.focus, Panel::Tree);
            // Tab and Enter stay in what is seen.
            app.handle_key(KeyCode::Tab);
            assert_eq!(app.focus, Panel::List);
            app.handle_key(KeyCode::Tab);
            assert_eq!(app.focus, Panel::Tree);
            app.handle_key(KeyCode::Enter);
            assert_eq!(app.focus, Panel::List);
            assert_eq!(titles(&mut app), ["Tree", "Records"]);
            // Another center too.
            keys(&mut app, "3");
            assert_eq!(titles(&mut app), ["Tree", "Raw"]);
            keys(&mut app, "2T");
            app.handle_key(KeyCode::Enter);
            assert_eq!(app.focus, Panel::Fields, "Enter goes on to the details");
            assert!(!app.zoom);
            app.set_view(View::Records);
            keys(&mut app, "zT");
            // Esc: to the records, then out of the zoom, with the tree asked for.
            app.handle_key(KeyCode::Esc);
            assert_eq!((app.focus, app.zoom), (Panel::List, true));
            app.handle_key(KeyCode::Esc);
            assert_eq!(titles(&mut app), ["Tree", "Records", "Fields", "Hex"]);
        }
        // The bottom panel as well shows rather than hides unseen.
        keys(&mut app, "zi");
        assert_eq!(titles(&mut app), ["Tree", "Records", "Fields", "Hex"]);
        keys(&mut app, "z]");
        assert_eq!(app.screen.tab, Tab::Details);
        assert_eq!(titles(&mut app), ["Tree", "Records", "Fields", "Hex"]);
        // From a panel below: out of the zoom, to the tree.
        app.show(Panel::Hex);
        keys(&mut app, "z");
        assert_eq!(titles(&mut app), ["Hex"]);
        keys(&mut app, "T");
        assert_eq!(app.focus, Panel::Tree);
        assert_eq!(titles(&mut app), ["Tree", "Records", "Fields", "Hex"]);
        // The tree alone, then hidden.
        keys(&mut app, "z");
        assert_eq!(titles(&mut app), ["Tree"]);
        keys(&mut app, "T");
        assert_eq!(titles(&mut app), ["Records", "Fields", "Hex"]);
        assert_eq!(app.focus, Panel::List);
    }

    #[test]
    fn help_lists_the_keys_of_what_is_shown() {
        let file = sample();
        let mut app = app(file.bytes());
        app.handle_key(KeyCode::Char('?'));
        let shown = screen_sized(&mut app, 140, 50);
        assert!(shown.contains("  z          zoom the panel"), "{shown}");
        assert!(shown.contains("│ Hex"), "{shown}");
        assert!(!shown.contains("unfold, fold"), "{shown}");
        // Scrolls on a small screen, down to the last key.
        for _ in 0..40 {
            app.handle_key(KeyCode::Char('j'));
        }
        let small = screen_sized(&mut app, 80, 24);
        assert!(small.contains("cursor; PgUp PgDn, g G"), "{small}");
        assert!(!small.contains("center: Summary"), "{small}");
        // Any other key closes it, and does nothing else.
        app.handle_key(KeyCode::Char('q'));
        assert!(!app.help);
        keys(&mut app, "T?");
        assert!(screen_sized(&mut app, 140, 50).contains("unfold, fold"));
    }

    #[test]
    fn decoding_anomalies_are_listed() {
        let file = damaged();
        let mut app = app(file.bytes());
        select(&mut app, "IMM");
        let screen = screen_sized(&mut app, 140, 45);
        assert!(
            screen.contains("invalid extension length 212 (+1)"),
            "{screen}"
        );
        assert!(sheet(&app).contains("MMPName missing or cut short"));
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
        assert!(screen.contains("│●      C2FE1  D3A8A8  BDT "), "{screen}");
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
        // Three bytes in hex, then their EBCDIC text: all but the first, which is
        // under the cursor.
        assert_eq!(highlighted, "D6C3OC");
        assert_eq!(inverted(buffer), "C4D");
    }

    /// Text of the cells in inverted terminal colors in the right half: the cursor.
    fn inverted(buffer: &ratatui::buffer::Buffer) -> String {
        inverted_from(buffer, buffer.area.width / 2)
    }

    /// From column `left` on.
    fn inverted_from(buffer: &ratatui::buffer::Buffer, left: u16) -> String {
        (0..buffer.area.height)
            .flat_map(|y| (left..buffer.area.width).map(move |x| (x, y)))
            .map(|at| &buffer[at])
            // Bold too, unlike the selected row of a list.
            .filter(|c| c.modifier.contains(Modifier::REVERSED | Modifier::BOLD))
            .filter(|c| c.fg == Color::Reset && c.bg == Color::Reset)
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn cursor_shows_in_bytes_and_text_whatever_the_focus() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "BDT");
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        // Starts on the name, "DOC00001", the selected field.
        for (focus, key, expected) in [
            (Panel::Fields, None, "C4D"),
            (Panel::Hex, Some(KeyCode::Right), "D6O"),
            (Panel::Hex, Some(KeyCode::Right), "C3C"),
            (Panel::List, None, "C3C"),
        ] {
            app.focus = focus;
            if let Some(key) = key {
                app.handle_key(key);
            }
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(inverted(buffer), expected, "{focus:?}");
            // The selected field is marked in both columns too.
            let selected: String = buffer
                .content()
                .iter()
                .filter(|c| c.bg == Color::DarkGray)
                .map(|c| c.symbol())
                .collect();
            assert_eq!(selected.len(), 7 * 3, "{selected}");
        }
    }

    #[test]
    fn medium_modification_keywords_are_shown() {
        let file = sample_named("sample-formmap.afp");
        let mut app = app(file.bytes());
        select(&mut app, "MMC");
        app.focus = Panel::Fields;
        let duplex = |d: &Detail| d.selected_part().unwrap().label == "X'F4' Duplex control";
        while !duplex(detail(&app)) {
            app.handle_key(KeyCode::Down);
        }
        assert!(sheet(&app).contains("Keyword X'F4'"));
        assert!(sheet(&app).contains("MO:DCA Reference, p. 290"));
        app.handle_key(KeyCode::Char('G'));
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│  Value  X'02' Normal duplex"), "{screen}");
    }

    #[test]
    fn boxes_hide_to_show_more_bytes() {
        let file = sample();
        let mut app = app(file.bytes());
        app.focus = Panel::Hex;
        select(&mut app, "IPD");
        let start = app.index.records[detail(&app).rec].offset;
        let rows = |screen: &str| {
            let row = |i: u64| format!("│{:>10X}  ", start + 16 * i);
            (0..100).take_while(|&i| screen.contains(&row(i))).count()
        };
        // Alone on the screen, 16 bytes a row.
        app.handle_key(KeyCode::Char('z'));
        let with = screen_sized(&mut app, 80, 40);
        assert!(with.contains("└SFType┘"));
        app.handle_key(KeyCode::Char('b'));
        let without = screen_sized(&mut app, 80, 40);
        assert!(!without.contains("└SFType┘"), "{without}");
        assert_eq!((rows(&with), rows(&without)), (17, 35), "{without}");

        // Colors, selected part, matches and cursor stay; the cursor stays in sight.
        app.handle_key(KeyCode::Char('G'));
        let mut terminal = Terminal::new(TestBackend::new(80, 40)).unwrap();
        for boxes in [false, true] {
            app.boxes = boxes;
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let cursor = inverted_from(terminal.backend().buffer(), 0);
            let byte = file.bytes()[detail(&app).cursor as usize];
            assert!(cursor.starts_with(&format!("{byte:02X}")), "{cursor}");
        }
        app.handle_key(KeyCode::Char('b'));
        select(&mut app, "BDT");
        type_search(&mut app, "x:C3F0");
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        assert!(buffer.content().iter().any(|c| c.bg == Color::Yellow));
        assert!(buffer.content().iter().any(|c| c.fg == Color::Blue));
    }

    /// An empty directory of its own for a test writing files.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("afpeek-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Replaces what the prompt proposes.
    fn type_path(app: &mut App, path: &std::path::Path) {
        while !app.prompt.as_ref().unwrap().1.is_empty() {
            app.handle_key(KeyCode::Backspace);
        }
        for c in path.to_str().unwrap().chars() {
            app.handle_key(KeyCode::Char(c));
        }
        app.handle_key(KeyCode::Enter);
    }

    fn keys(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle_key(KeyCode::Char(c));
        }
    }

    #[test]
    fn text_is_edited_then_saved() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        app.handle_key(KeyCode::Char('w'));
        assert!(app.message.as_deref().unwrap().starts_with("No change"));
        // Straight on the text found.
        type_search(&mut app, "ptx:12 example");
        let rec = app.current_record().unwrap();
        app.handle_key(KeyCode::Char('e'));
        let shown = screen_sized(&mut app, 100, 24);
        assert!(shown.contains("pieces, CP500"), "{shown}");
        assert!(shown.contains("│Jane Doe"), "{shown}");
        app.handle_key(KeyCode::Enter);
        for _ in "12 Example Street".chars() {
            app.handle_key(KeyCode::Backspace);
        }
        keys(&mut app, "12 rue du Bac €");
        app.handle_key(KeyCode::Enter);
        // Refused: the text stays to be corrected.
        let shown = screen_sized(&mut app, 100, 24);
        assert!(shown.contains("'€' has no code"), "{shown}");
        app.handle_key(KeyCode::Backspace);
        app.handle_key(KeyCode::Backspace);
        app.handle_key(KeyCode::Enter);
        assert!(app.editor.as_ref().unwrap().input.is_none());
        assert_eq!(app.edits.len(), 1);
        app.handle_key(KeyCode::Esc);
        let shown = screen_sized(&mut app, 160, 30);
        assert!(shown.contains("│~      C32AA"), "{shown}");
        assert!(
            shown.contains("Jane Doe | 12 rue du Bac | 75000"),
            "{shown}"
        );
        assert!(shown.contains("1 change, w: save"), "{shown}");
        // Seen decoded, at its offset in the file.
        app.show(Panel::Fields);
        app.focus = Panel::Hex;
        let shown = screen_sized(&mut app, 140, 40);
        assert!(shown.contains("│     C32AA  5A"), "{shown}");
        assert_eq!(app.edits.edited(rec).unwrap().record.length, 3823 - 4);

        // Quitting asks first.
        assert!(app.handle_key(KeyCode::Char('q')));
        assert!(screen(&mut app).contains("Quit and lose 1 change?"));
        assert!(app.handle_key(KeyCode::Char('n')));

        app.handle_key(KeyCode::Char('w'));
        let shown = screen_sized(&mut app, 100, 24);
        assert!(
            shown.contains(" Changes ") && shown.contains("~ PTX Jane Doe"),
            "{shown}"
        );
        assert!(shown.contains("Save as: sample-edited.afp"), "{shown}");
        let dir = scratch("save");
        let path = dir.join("edited.afp");
        type_path(&mut app, &path);
        while app.export.is_some() {
            app.advance_export();
        }
        assert!(app.message.as_deref().unwrap().starts_with("Wrote "));
        let written = std::fs::read(&path).unwrap();
        assert_eq!(written.len(), file.bytes().len() - 4);
        assert!(Index::build(&written).anomalies.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        // Saved: nothing to lose.
        assert!(screen(&mut app).contains("1 change, saved"));
        assert!(!app.handle_key(KeyCode::Char('q')));
    }

    #[test]
    fn records_and_elements_are_deleted_and_undone() {
        let file = sample_named("sample-index.afp");
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        // A record: at once.
        select(&mut app, "NOP");
        app.focus = Panel::List;
        app.handle_key(KeyCode::Char('d'));
        assert_eq!(app.edits.len(), 1);
        assert!(
            app.message
                .as_deref()
                .unwrap()
                .starts_with("Deleted NOP afpeek sample")
        );
        app.handle_key(KeyCode::Char('d'));
        assert_eq!(app.message.as_deref(), Some("Already deleted (U: restore)"));
        app.handle_key(KeyCode::Char('e'));
        assert_eq!(
            app.message.as_deref(),
            Some("Cannot edit: deleted (U: restore)")
        );

        // A page: after a confirmation.
        app.go_to_page(2);
        app.handle_key(KeyCode::Char('d'));
        assert!(screen_sized(&mut app, 120, 30).contains("Delete BPG PGN00002, 14 records?"));
        app.handle_key(KeyCode::Char('x'));
        assert!(
            app.edits.len() == 1 && app.menu.is_none(),
            "any other key is no"
        );
        app.handle_key(KeyCode::Char('d'));
        app.handle_key(KeyCode::Char('y'));
        assert_eq!(app.edits.len(), 2);
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let crossed = terminal.backend().buffer().content().iter();
        let crossed = crossed.filter(|c| c.modifier.contains(Modifier::CROSSED_OUT));
        assert!(crossed.count() > 100);
        app.handle_key(KeyCode::Char('w'));
        let shown = screen_sized(&mut app, 120, 30);
        assert!(shown.contains("- BPG PGN00002, 14 records"), "{shown}");
        assert!(shown.contains("offsets that will be wrong"), "{shown}");
        app.handle_key(KeyCode::Esc);

        // Undone, from anywhere, going back there.
        app.go_to_page(4);
        app.handle_key(KeyCode::Char('u'));
        assert_eq!(app.message.as_deref(), Some("Undone, 1 change left"));
        assert_eq!(app.tree().page_of(app.current_record().unwrap()), Some(2));
        app.handle_key(KeyCode::Char('u'));
        app.handle_key(KeyCode::Char('u'));
        assert_eq!(app.message.as_deref(), Some("Nothing to undo"));
        assert!(!app.handle_key(KeyCode::Char('q')));
    }

    #[test]
    fn one_change_is_restored() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        app.focus = Panel::List;
        app.go_to_page(2);
        keys(&mut app, "dy");
        // Something else since, then back on a record of the page.
        select(&mut app, "NOP");
        keys(&mut app, "d");
        app.go_to_page(2);
        app.handle_key(KeyCode::Down);
        keys(&mut app, "U");
        assert_eq!(
            app.message.as_deref(),
            Some("Restored BPG PGN00002, 14 records (u: undo)")
        );
        assert_eq!(app.edits.len(), 1, "the NOP is still deleted");
        keys(&mut app, "U");
        assert_eq!(
            app.message.as_deref(),
            Some("This record is as in the file")
        );
        keys(&mut app, "u");
        assert_eq!(app.edits.len(), 2);
    }

    #[test]
    fn bytes_are_edited_in_hex() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        select(&mut app, "TLE");
        let length = app.index.records[app.current_record().unwrap() as usize].length;
        keys(&mut app, "E");
        assert_eq!((app.screen.view, app.focus), (View::Records, Panel::Hex));
        // The value's last digit, "0001" to "0002": keys of the view are typed.
        app.handle_key(KeyCode::End);
        keys(&mut app, "f2");
        let shown = screen_sized(&mut app, 140, 40);
        assert!(shown.contains("AttVal  \"0002\""), "{shown}");
        assert!(shown.contains(" Hex — CP500 — editing "), "{shown}");
        assert!(shown.contains("EDIT  0-9 a-f: replace"), "{shown}");
        assert!(app.edits.is_empty(), "a draft until applied");
        // One byte more, typed as text: the triplet's own length is not touched.
        app.handle_key(KeyCode::End);
        keys(&mut app, "o");
        app.handle_key(KeyCode::Tab);
        keys(&mut app, "q");
        app.handle_key(KeyCode::Enter);
        let message = app.message.clone().unwrap();
        assert!(message.starts_with("Changed, with 1 anomaly"), "{message}");
        let rec = app.current_record().unwrap();
        assert_eq!(app.edits.edited(rec).unwrap().record.length, length + 1);
        keys(&mut app, "w");
        let shown = screen_sized(&mut app, 140, 40);
        assert!(
            shown.contains("~ TLE CustomerId = 0002 ! 1 anomaly"),
            "{shown}"
        );
        app.handle_key(KeyCode::Esc);

        // Canceled: as before.
        keys(&mut app, "E");
        app.handle_key(KeyCode::End);
        keys(&mut app, "xx");
        assert_eq!(app.draft.as_ref().unwrap().edited.record.length, length - 1);
        app.handle_key(KeyCode::Esc);
        assert_eq!(app.edits.edited(rec).unwrap().record.length, length + 1);
        keys(&mut app, "U");
        assert!(app.edits.is_empty());
        assert!(screen_sized(&mut app, 140, 40).contains("AttVal  \"0001\""));
    }

    /// Selects the first part with this label.
    fn select_part(app: &mut App, label: &str) {
        app.sync_detail();
        let detail = app.detail.as_mut().unwrap();
        let flat = detail.decoded.flatten();
        let i = flat.iter().position(|(_, p)| p.label == label).unwrap();
        detail.select(i);
    }

    #[test]
    fn fields_are_edited_by_type() {
        let file = sample_named("sample-formmap.afp");
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        // From the list: to the fields first.
        select(&mut app, "TLE");
        keys(&mut app, "e");
        assert_eq!((app.screen.view, app.focus), (View::Records, Panel::Fields));
        // Text, with the length of its triplet.
        select_part(&mut app, "AttVal");
        keys(&mut app, "e");
        let shown = screen_sized(&mut app, 140, 40);
        assert!(shown.contains("┌ AttVal — Attribute Value ─"), "{shown}");
        keys(&mut app, "/25");
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.message.as_deref(), Some("Changed (u: undo, w: save)"));
        let shown = screen_sized(&mut app, 140, 40);
        assert!(shown.contains("AttVal  \"0001/25\""), "{shown}");

        // A number, refused then corrected.
        select(&mut app, "MDD");
        select_part(&mut app, "XmUnits");
        keys(&mut app, "e9");
        app.handle_key(KeyCode::Enter);
        assert!(screen(&mut app).contains(" from 0 to 65535 "));
        app.handle_key(KeyCode::Backspace);
        app.handle_key(KeyCode::Backspace);
        app.handle_key(KeyCode::Enter);
        assert_eq!(detail(&app).selected_part().unwrap().value_text(), "1440");

        // A code, from the list or typed.
        select(&mut app, "MFC");
        select_part(&mut app, "MFCScpe");
        keys(&mut app, "e");
        assert!(screen(&mut app).contains("X'01' Print file level MFC"));
        app.handle_key(KeyCode::Up);
        app.handle_key(KeyCode::Enter);
        let value = |app: &App| detail(app).selected_part().unwrap().value_text();
        assert_eq!(value(&app), "X'01' Print file level MFC");
        keys(&mut app, "e");
        app.handle_key(KeyCode::Backspace);
        keys(&mut app, "z3");
        app.handle_key(KeyCode::Enter);
        assert_eq!(value(&app), "X'03' Document level MFC, selected document");

        // Flags.
        select_part(&mut app, "MFCFlgs");
        keys(&mut app, "e ");
        assert!(screen(&mut app).contains("B'0' Activate Medium Finishing Control  Process"));
        app.handle_key(KeyCode::Enter);
        assert!(value(&app).starts_with("X'00'"), "{}", value(&app));

        // Lengths and others say why.
        select_part(&mut app, "Tlength");
        keys(&mut app, "e");
        let message = app.message.clone().unwrap();
        assert!(
            message.contains("a length, set from what it counts"),
            "{message}"
        );
        assert!(app.field_editor.is_none());
    }

    #[test]
    fn raw_view_shows_the_whole_file() {
        let file = damaged();
        let mut app = app_with(file.bytes());
        // Where the hex cursor is.
        select(&mut app, "BPG");
        let at = detail(&app).position();
        keys(&mut app, "3");
        assert_eq!((app.screen.view, app.focus), (View::Raw, Panel::Raw));
        assert_eq!(app.raw.cursor(), at);
        let shown = screen_sized(&mut app, 120, 30);
        assert!(
            shown.contains(&format!(" Raw — CP500 — {at:X} ")),
            "{shown}"
        );
        // Records are named where they begin.
        assert!(shown.contains("PGP00001]··L¿ö  BNG IMM"), "{shown}");

        // To the first anomaly: seven bytes in no record, in red.
        app.selected = 0;
        keys(&mut app, "a");
        let stray = app.index.anomalies[0].offset;
        assert_eq!(app.raw.cursor(), stray);
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let cells = terminal.backend().buffer().content().iter();
        let red = cells
            .filter(|c| c.fg == Color::Red && c.symbol() != " ")
            .count();
        // The first one is under the cursor; 2 digits and a character each.
        assert_eq!(red, 6 * 3);

        // Moves select the record under the cursor, which Esc goes back to.
        app.handle_key(KeyCode::Home);
        assert_eq!(app.current_record(), Some(0));
        keys(&mut app, ":1a");
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.raw.cursor(), 0x1A);
        app.handle_key(KeyCode::Esc);
        assert_eq!(app.screen.view, View::Records);
        assert_eq!(app.current_record(), Some(1));
        assert_eq!(detail(&app).position(), 0x1A);

        // From anywhere, and past the end.
        keys(&mut app, ":ffffffff");
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.raw.cursor(), file.bytes().len() as u64 - 1);
        assert!(
            app.message
                .as_deref()
                .unwrap()
                .starts_with("The file ends at")
        );
        // Matches and pages are followed.
        type_search(&mut app, "DOC00001");
        let hit = app.search.as_ref().unwrap().hits[0].range.start;
        assert_eq!(app.raw.cursor(), hit);
        app.go_to_page(1);
        let page = app.index.records[app.current_record().unwrap() as usize].offset;
        assert_eq!(app.raw.cursor(), page);
    }

    #[test]
    fn raw_bytes_are_typed_saved_and_opened() {
        let file = sample();
        let mut app = app(file.bytes());
        // Not with changes to records pending.
        select(&mut app, "NOP");
        keys(&mut app, "d3e");
        assert!(!app.raw.typing);
        assert!(
            app.message
                .as_deref()
                .unwrap()
                .starts_with("Records were changed")
        );
        app.handle_key(KeyCode::Esc);
        keys(&mut app, "u3");
        app.go_to_page(1);
        let at = app.raw.cursor();
        // The length of the BPG, wrong on purpose: not refused, nor fixed.
        keys(&mut app, "lle");
        let shown = screen_sized(&mut app, 120, 30);
        assert!(shown.contains("EDIT RAW  0-9 a-f: replace"), "{shown}");
        keys(&mut app, "ff");
        app.handle_key(KeyCode::Esc);
        assert!(!app.raw.typing);
        // The cursor stays where it is moved, the record not decoded as changed.
        keys(&mut app, "l");
        assert_eq!(app.raw.cursor(), at + 4);
        let shown = screen_sized(&mut app, 120, 30);
        assert!(shown.contains("1 change to bytes, w: save"), "{shown}");
        app.handle_key(KeyCode::Esc);
        keys(&mut app, "d");
        assert!(app.message.as_deref().unwrap().contains("changed in Raw"));
        assert!(app.edits.is_empty());
        assert!(app.handle_key(KeyCode::Char('q')) && app.confirm.is_some());
        keys(&mut app, "n");

        keys(&mut app, "w");
        let shown = screen_sized(&mut app, 120, 30);
        assert!(shown.contains("Nothing is recomputed"), "{shown}");
        let dir = scratch("raw");
        let path = dir.join("raw.afp");
        type_path(&mut app, &path);
        while app.export.is_some() {
            app.advance_export();
        }
        let written = std::fs::read(&path).unwrap();
        let differ = written.iter().zip(file.bytes()).enumerate();
        let differ: Vec<_> = differ
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(differ, [at as usize + 2]);
        assert!(!Index::build(&written).anomalies.is_empty());
        // Opened next, at the same place.
        let reopen = app.reopen.clone().unwrap();
        assert_eq!(reopen.path, path.to_str().unwrap());
        assert_eq!(reopen.screen.view, View::Raw);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saved_file_is_opened_on_demand() {
        let file = sample();
        let mut app = app(file.bytes());
        keys(&mut app, "o");
        assert!(
            app.message
                .as_deref()
                .unwrap()
                .starts_with("No file written")
        );
        select(&mut app, "NOP");
        keys(&mut app, "dw");
        let dir = scratch("open");
        let path = dir.join("new.afp");
        type_path(&mut app, &path);
        while app.export.is_some() {
            app.advance_export();
        }
        assert!(app.message.as_deref().unwrap().ends_with("o: open it"));
        assert!(app.reopen.is_none());
        keys(&mut app, "o");
        assert_eq!(app.reopen.as_ref().unwrap().screen.view, View::Records);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn triplets_are_added_and_removed() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "TLE");
        app.focus = Panel::Fields;
        keys(&mut app, "+");
        let shown = screen_sized(&mut app, 120, 40);
        assert!(shown.contains(" Add to this TLE "), "{shown}");
        assert!(shown.contains("X'80' Attribute Qualifier"), "{shown}");
        assert!(!shown.contains("missing"), "{shown}");
        // Filtered, then chosen; the first value to fill in is selected.
        keys(&mut app, "attribute q");
        app.handle_key(KeyCode::Enter);
        let message = app.message.clone().unwrap();
        assert!(
            message.starts_with("Added X'80' Attribute Qualifier (e:"),
            "{message}"
        );
        assert_eq!(detail(&app).selected_part().unwrap().label, "SeqNum");
        keys(&mut app, "e");
        app.handle_key(KeyCode::Backspace);
        keys(&mut app, "7");
        app.handle_key(KeyCode::Enter);
        assert_eq!(detail(&app).selected_part().unwrap().value_text(), "7");
        // Not one for a TLE: said, and done.
        keys(&mut app, "+medium ori");
        app.handle_key(KeyCode::Enter);
        assert!(app.message.as_deref().unwrap().contains("not listed here"));
        keys(&mut app, "-");
        assert_eq!(app.message.as_deref(), Some("Changed (u: undo, w: save)"));
        let shown = screen_sized(&mut app, 120, 60);
        assert!(!shown.contains("Medium Orientation"), "{shown}");
        // One that is needed, once removed.
        select_part(&mut app, "AttVal");
        keys(&mut app, "-+");
        let shown = screen_sized(&mut app, 120, 40);
        assert!(shown.contains("X'36' Attribute Value missing"), "{shown}");
        app.handle_key(KeyCode::Esc);
        // Nothing to add to some.
        select(&mut app, "NOP");
        keys(&mut app, "+");
        assert_eq!(
            app.message.as_deref(),
            Some("Cannot add: nothing can be added here")
        );
    }

    #[test]
    fn records_are_added_filled_in_and_saved() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        app.focus = Panel::List;
        app.go_to_page(2);
        let rows = app.rows.len(&app.index);
        keys(&mut app, "+");
        let shown = screen_sized(&mut app, 120, 30);
        assert!(
            shown.contains(" Add after this record, in: Page "),
            "{shown}"
        );
        keys(&mut app, "presentation text o");
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.rows.len(&app.index), rows + 2, "with its End");
        assert!(
            app.message
                .as_deref()
                .unwrap()
                .starts_with("Added BPT NEW00001")
        );
        let begin = app.current_record().unwrap();
        // In the text object just added.
        keys(&mut app, "+");
        assert!(screen_sized(&mut app, 120, 30).contains("in: Presentation Text Object"));
        keys(&mut app, "PTX");
        app.handle_key(KeyCode::Enter);
        let shown = screen_sized(&mut app, 160, 30);
        assert!(shown.contains("│+"), "{shown}");
        assert!(
            shown.contains("Presentation Text Data          New text"),
            "{shown}"
        );
        assert!(shown.contains("3 changes, w: save"), "{shown}");
        // Its text, as any other.
        keys(&mut app, "e");
        app.handle_key(KeyCode::Enter);
        keys(&mut app, " here");
        app.handle_key(KeyCode::Enter);
        app.handle_key(KeyCode::Esc);
        // Each key elsewhere works on it too.
        for key in ["j", "k", "*", "i", "3", "2", "1", "a"] {
            app.selected = app.rows.row_of_record(begin as usize);
            keys(&mut app, key);
            screen_sized(&mut app, 160, 30);
        }
        app.set_view(View::Records);
        app.focus = Panel::List;

        keys(&mut app, "w");
        let shown = screen_sized(&mut app, 120, 30);
        for expected in ["+ BPT NEW00001", "+ PTX New text here", "+ EPT NEW00001"] {
            assert!(shown.contains(expected), "{expected}\n{shown}");
        }
        let dir = scratch("add");
        let path = dir.join("added.afp");
        type_path(&mut app, &path);
        while app.export.is_some() {
            app.advance_export();
        }
        let written = std::fs::read(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let copy = Index::build(&written);
        assert!(copy.anomalies.is_empty());
        assert_eq!(copy.records.len(), app.index.records.len() + 3);

        // Deleted: taken out whole, and undone.
        app.selected = app.rows.row_of_record(begin as usize);
        keys(&mut app, "d");
        assert_eq!(
            app.message.as_deref(),
            Some("Removed BPT NEW00001, 3 records (u: undo)")
        );
        assert_eq!(app.rows.len(&app.index), rows);
        assert_eq!(acronym(&app), "BPG", "the record they were after");
        keys(&mut app, "u");
        assert_eq!(app.rows.len(&app.index), rows + 3);
        keys(&mut app, "uuu");
        assert!(app.edits.is_empty());
        assert_eq!(app.rows.len(&app.index), rows);
    }

    #[test]
    fn elements_are_renamed() {
        let file = sample_named("sample-formmap.afp");
        let mut app = app(file.bytes());
        select(&mut app, "BMO");
        select_part(&mut app, "OvlyName");
        keys(&mut app, "eX");
        app.handle_key(KeyCode::Enter);
        // "O1SAMPLEX" is 9 bytes.
        assert!(screen(&mut app).contains(" 8 bytes at most "));
        app.handle_key(KeyCode::Backspace);
        app.handle_key(KeyCode::Backspace);
        app.handle_key(KeyCode::Enter);
        let message = app.message.clone().unwrap();
        assert!(message.starts_with("Renamed, but MMO at "), "{message}");
        assert_eq!(app.edits.len(), 2, "the EMO too");
        app.set_view(View::Records);
        let node = app.tree().node_of(app.current_record().unwrap()).unwrap();
        assert_eq!(app.name(node), "BMO O1SAMPL");
        keys(&mut app, "u");
        assert!(app.edits.is_empty());
    }

    #[test]
    fn text_and_fields_of_a_ptx() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "PTX");
        select_part(&mut app, "DSPLCMNT");
        keys(&mut app, "e");
        assert!(app.field_editor.is_some() && app.editor.is_none());
        app.handle_key(KeyCode::Esc);
        select_part(&mut app, "TRNDATA");
        keys(&mut app, "e");
        assert!(app.editor.is_some());
    }

    #[test]
    fn edited_image_data_decodes_with_its_object() {
        let file = sample();
        let mut app = app(file.bytes());
        // The second IPD of the first image continues its data.
        select(&mut app, "IPD");
        app.selected += 1;
        app.sync_detail();
        let before = screen_sized(&mut app, 160, 50);
        assert!(before.contains("DATA (continued)"));
        keys(&mut app, "E");
        app.handle_key(KeyCode::End);
        let shown = screen_sized(&mut app, 160, 50);
        assert!(
            shown.contains("DATA (continued)") || shown.contains("End Segment"),
            "{shown}"
        );
        assert_eq!(detail(&app).decoded.anomalies.len(), 0);
        let end = app.index.records[app.current_record().unwrap() as usize].end();
        assert_eq!(detail(&app).position(), end - 1);
    }

    #[test]
    fn deleting_what_is_used_says_so() {
        let file = sample_named("sample-formmap.afp");
        let mut app = app(file.bytes());
        select(&mut app, "BMO");
        app.handle_key(KeyCode::Char('d'));
        let shown = screen_sized(&mut app, 140, 30);
        assert!(
            shown.contains("Delete BMO O1SAMPLE, 10 records, still named by MMO"),
            "{shown}"
        );
        // Not on an anomaly: the record after it is not selected.
        let file = damaged();
        let mut app = app_with(file.bytes());
        app.set_view(View::Records);
        app.select_anomaly(0);
        app.handle_key(KeyCode::Char('d'));
        assert!(app.edits.is_empty() && app.confirm.is_none());
    }

    #[test]
    fn page_is_extracted() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        app.go_to_page(4);
        app.handle_key(KeyCode::Char('x'));
        let shown = screen_sized(&mut app, 80, 24);
        for expected in [
            "BPG PGN00004  as a document, with the resources",
            "its records only, Begin to End",
            "its text (UTF-8)",
            "BDT DOC00001  as a document",
        ] {
            assert!(shown.contains(expected), "{expected}\n{shown}");
        }
        app.handle_key(KeyCode::Enter);
        let shown = screen_sized(&mut app, 80, 24);
        assert!(shown.contains("Extract to: sample-page-4.afp"), "{shown}");

        let dir = scratch("extract");
        let path = dir.join("page.afp");
        type_path(&mut app, &path);
        assert!(app.export.is_some());
        while app.export.is_some() {
            app.advance_export();
        }
        let message = app.message.clone().unwrap();
        assert!(
            message.starts_with("Wrote ") && !message.contains("missing"),
            "{message}"
        );
        let written = std::fs::read(&path).unwrap();
        assert_eq!(Index::build(&written).tree.pages().len(), 1);

        // Never over a file: the prompt stays to change the name.
        app.handle_key(KeyCode::Char('x'));
        app.handle_key(KeyCode::Enter);
        type_path(&mut app, &path);
        assert!(app.export.is_none());
        assert!(matches!(app.prompt, Some((PromptKind::Extract(_), _))));
        assert!(app.message.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), written);

        // Canceled: nothing is left.
        let other = dir.join("other.afp");
        type_path(&mut app, &other);
        assert!(other.exists());
        assert!(app.handle_key(KeyCode::Char('q')), "only cancels");
        assert!(!other.exists() && app.export.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn embedded_font_is_extracted() {
        let file = sample();
        let mut app = app(file.bytes());
        select(&mut app, "OCD");
        app.handle_key(KeyCode::Char('x'));
        let shown = screen_sized(&mut app, 80, 24);
        assert!(
            shown.contains("BOC OC000001  the object it contains (.ttf)"),
            "{shown}"
        );
        app.handle_key(KeyCode::Enter);
        let (_, proposed) = app.prompt.clone().unwrap();
        assert_eq!(proposed, "sample-OC000001.ttf");
        app.handle_key(KeyCode::Esc);
        assert!(app.prompt.is_none() && app.export.is_none());
    }

    #[test]
    fn records_show_what_they_hold() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        select(&mut app, "PTX");
        let shown = screen_sized(&mut app, 160, 40);
        assert!(
            shown.contains("len=51     Presentation Text Data          afpeek sample · Letter"),
            "{shown}"
        );
        assert!(shown.contains("DocumentType = Letter"), "{shown}");
        // No room for both the name and the content.
        app.screen.tree = true;
        let shown = screen_sized(&mut app, 72, 40);
        assert!(shown.contains("PTX  afpeek sample"), "{shown}");
    }

    #[test]
    fn types_are_completed() {
        let file = sample();
        let mut app = app(file.bytes());
        let input = |app: &App| app.prompt.as_ref().map(|(_, input)| input.clone());
        let keys = |app: &mut App, text: &str| {
            for c in text.chars() {
                app.handle_key(KeyCode::Char(c));
            }
        };
        keys(&mut app, "/sf:bp");
        let shown = screen_sized(&mut app, 80, 24);
        assert!(shown.contains("types — Tab: next"), "{shown}");
        // In the file, with their counts, before the others.
        let at = |name: &str| {
            shown
                .find(name)
                .unwrap_or_else(|| panic!("{name}\n{shown}"))
        };
        assert!(at("BPG   Begin Page") < at("BPF   Begin Print File"));
        assert!(at("BPT   Begin Presentation Text Object") < at("BPF   Begin Print File"));

        app.handle_key(KeyCode::Tab);
        assert_eq!(input(&app).as_deref(), Some("sf:BPG"));
        app.handle_key(KeyCode::Down);
        assert_eq!(input(&app).as_deref(), Some("sf:BPS"));
        app.handle_key(KeyCode::BackTab);
        app.handle_key(KeyCode::Enter);
        assert_eq!(input(&app), None);
        assert_eq!(acronym(&app), "BPG");

        // Part of a name; Enter completes what is not a type, then searches.
        keys(&mut app, "/sf:tag");
        app.handle_key(KeyCode::Enter);
        assert_eq!(input(&app).as_deref(), Some("sf:TLE"));
        app.handle_key(KeyCode::Enter);
        assert_eq!(acronym(&app), "TLE");

        // Nothing fits: said at once, and the prompt stays to be corrected.
        keys(&mut app, "/sf:XYZ");
        assert!(screen_sized(&mut app, 80, 24).contains("No such type"));
        app.handle_key(KeyCode::Enter);
        assert_eq!(input(&app).as_deref(), Some("sf:XYZ"));
        app.handle_key(KeyCode::Esc);
        assert!(!screen_sized(&mut app, 80, 24).contains("No such type"));
        // Other searches are left alone.
        keys(&mut app, "/BP");
        app.handle_key(KeyCode::Tab);
        assert_eq!(input(&app).as_deref(), Some("BP"));
    }

    #[test]
    fn text_is_found_as_shown() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        // Page 4 places each letter of this font on its own, in UTF-16BE.
        type_search(&mut app, "ptx:truetype font");
        assert_eq!(acronym(&app), "PTX");
        assert_eq!(app.text_column, TextColumn::Ascii);
        app.show(Panel::Matches);
        let shown = screen_sized(&mut app, 160, 20);
        assert!(
            shown.contains("PTX  #4   Embedded TrueType font: DejaVu"),
            "{shown}"
        );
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
        app.start_search("sf:XYZ".into());
        assert_eq!(
            app.message.as_deref(),
            Some("Search: unknown structured field XYZ")
        );
        type_search(&mut app, "zzzzzz");
        assert_eq!(
            app.message.as_deref(),
            Some("No match for zzzzzz; ptx:zzzzzz reads text as shown")
        );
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
        app.rows.update(&app.index, &app.edits);
        type_search(&mut app, "page:4");
        assert!(app.search.as_ref().unwrap().current.is_none());
        assert!(screen(&mut app).contains("/page:4  searching"));
        // The rest of the file arrives: the page is found.
        let mut chunk = Index::default();
        app.progress = builder.advance(usize::MAX, &mut chunk);
        app.index.append(chunk);
        app.rows.update(&app.index, &app.edits);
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
        let panels = [
            Panel::Tree,
            Panel::Summary,
            Panel::List,
            Panel::Raw,
            Panel::Fields,
            Panel::Hex,
            Panel::Matches,
            Panel::Anomalies,
            Panel::Changes,
        ];
        for focus in panels {
            app.show(focus);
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
            boxes: false,
            view: View::Records,
            tree: false,
            panel: true,
        };
        let mut app = App::new("sample.afp".into(), data, Envelope::Sf, config);
        app.index = Index::build(data);
        app.rows.update(&app.index, &app.edits);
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
        assert_eq!(
            app.message.as_deref(),
            Some("No match for LOREM; ptx:LOREM reads text as shown")
        );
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
        app.focus = Panel::Fields;
        app.handle_key(KeyCode::Up);
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│  TRN Transparent Data  \"Lorem"));
        assert!(screen.contains("│    TYPE  X'DB' Transparent Data"));
        assert!(sheet(&app).contains("PTOCA Reference, p. 115"));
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
        app.focus = Panel::Fields;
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
        assert!(sheet(&app).contains("Self-defining field, extended format"));
        assert!(sheet(&app).contains("IOCA Reference, p. 73"));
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
        app.focus = Panel::Fields;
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
        assert!(sheet(&app).contains("Drawing order X'C0', long format"));
        assert!(sheet(&app).contains("GOCA for AFP Reference, p. 90"));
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
        app.focus = Panel::Fields;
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
        assert!(sheet(&app).contains("Special functions, bar code type X'20'"));
        assert!(sheet(&app).contains("BCOCA Reference, p. 131"));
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
        app.focus = Panel::Fields;
        while detail(&app).selected_part().unwrap().label != "CodePoint" {
            app.handle_key(KeyCode::Down);
        }
        let screen = screen_sized(&mut app, 160, 50);
        assert!(screen.contains("│Repeating group 1"), "{screen}");
        assert!(screen.contains("│  CodePoint  193"), "{screen}");
        assert!(sheet(&app).contains("FOCA Reference, p. 140"));
    }

    #[test]
    fn info_opens_on_a_field() {
        let file = sample();
        let mut app = app(file.bytes());
        // A part whose sheet is longer than a small popup.
        let (row, part) = (0..app.rows.len(&app.index))
            .find_map(|row| {
                app.selected = row;
                app.sync_detail();
                let detail = app.detail.as_mut()?;
                (0..detail.decoded.flatten().len()).find_map(|i| {
                    detail.select(i);
                    (detail.info().len() > 7).then_some((row, i))
                })
            })
            .expect("a part with a long info sheet");
        app.selected = row;
        app.sync_detail();
        app.detail.as_mut().unwrap().select(part);
        app.focus = Panel::Fields;
        assert!(!screen_sized(&mut app, 80, 24).contains(" Info "));
        app.handle_key(KeyCode::Enter);
        let label = detail(&app).selected_part().unwrap().label.to_string();
        let shown = screen_sized(&mut app, 80, 24);
        assert!(shown.contains("┌ Info ─"), "{shown}");
        assert!(shown.contains(&format!("│{label}  ")), "{shown}");
        // Scrolls when it does not fit.
        let shown = screen_sized(&mut app, 80, 10);
        assert!(shown.contains(" ▼ 1–"), "{shown}");
        app.handle_key(KeyCode::Char('G'));
        assert!(screen_sized(&mut app, 80, 10).contains(" ▲  "));
        // Any other key closes it, on the same field.
        app.handle_key(KeyCode::Char('x'));
        assert!(!app.info && app.menu.is_none());
        assert_eq!(detail(&app).selected, part);
    }

    #[test]
    fn lists_show_what_they_hide() {
        let file = sample();
        let mut app = app(file.bytes());
        app.show(Panel::Tree);
        app.set_view(View::Records);
        let len = app.rows.len(&app.index);
        // Too low for the details; the tree's border ends before the records'.
        let borders = |app: &mut App| {
            let screen = screen_sized(app, 100, 10);
            let line = screen.lines().rev().find(|l| l.starts_with('└')).unwrap();
            let (tree, records) = line.split_once('┘').unwrap();
            (tree.to_owned(), records.to_owned(), screen)
        };
        let (tree, records, screen) = borders(&mut app);
        assert!(records.contains(&format!(" ▼ 1–6/{len} ")), "{screen}");
        assert!(tree.contains(" ▼ ") && !tree.contains('▲'), "{screen}");

        app.handle_key(KeyCode::Char('G'));
        let (_, records, screen) = borders(&mut app);
        assert!(
            records.contains(&format!(" ▲  {}–{len}/{len} ", len - 5)),
            "{screen}"
        );
        app.focus = Panel::Tree;
        app.handle_key(KeyCode::Char('G'));
        let (tree, _, screen) = borders(&mut app);
        assert!(tree.contains(" ▲ ") && !tree.contains('▼'), "{screen}");
    }

    #[test]
    fn summary_counts_what_the_file_holds() {
        let file = sample_named("sample-font.afp");
        let mut app = app(file.bytes());
        app.set_view(View::Summary);
        app.indexed_in = Some(Duration::from_millis(200));
        let screen = screen(&mut app);
        for expected in [
            "│ Envelope    0x5A stream",
            "│ Indexed     0.2 s, 3.9 MiB/s",
            "│ Page groups 3",
            "│ Pages       4",
            "│ Records     229",
            "│ Resources   6  inline",
            "│      1  BFN  Font",
            "│ References  12  Map, Include",
            "│      4  MCF  Map Coded Font",
            "│ Anomalies   0",
        ] {
            assert!(screen.contains(expected), "{expected}\n{screen}");
        }
        // Data objects are left to the CLI and the Matches tab.
        assert!(!screen.contains("Objects"), "{screen}");
        let file = damaged();
        let mut damaged = app_with(file.bytes());
        damaged.set_view(View::Summary);
        let shown = screen_sized(&mut damaged, 140, 60);
        assert!(shown.contains("│ Anomalies   5"), "{shown}");
        assert!(shown.contains("│      2  missing End"), "{shown}");
    }

    #[test]
    fn summary_scrolls_on_a_small_screen() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Summary);
        assert_eq!(app.focus, Panel::Summary);
        let bottom = |app: &mut App| {
            let screen = screen_sized(app, 80, 24);
            let line = screen.lines().rev().find(|l| l.starts_with('└')).unwrap();
            line.split('┘').next().unwrap().to_owned()
        };
        assert!(bottom(&mut app).contains(" ▼ 1–"));
        app.handle_key(KeyCode::Char('G'));
        assert!(bottom(&mut app).contains(" ▲  "));
        app.handle_key(KeyCode::Char('g'));
        assert!(bottom(&mut app).contains(" ▼ 1–"));
    }

    #[test]
    fn loading_shows_throughput_and_time_left() {
        let text = |done, total, ms| {
            loading_lines(Progress { done, total }, Duration::from_millis(ms))
                .iter()
                .map(|l| l.to_string())
                .collect::<Vec<_>>()
        };
        // A quarter of 4 GiB in 2 s: 512 MiB/s, 6 s left.
        assert_eq!(
            text(1 << 30, 4 << 30, 2000),
            [" Indexing    25% of 4.0 GiB", "   512.0 MiB/s, 6.0 s left"]
        );
        assert_eq!(
            text(0, 100, 0),
            [" Indexing    0% of 100 bytes", "   …, … left"]
        );
        assert_eq!(
            text(4 << 20, 4 << 20, 500),
            [" Indexed     0.5 s, 8.0 MiB/s"]
        );
        assert_eq!(duration_text(75.0), "1 min 15 s");
        assert_eq!(duration_text(3700.0), "1 h 1 min");
        assert_eq!(duration_text(12.4), "12 s");
    }

    #[test]
    fn tabs_switch_with_brackets() {
        let file = damaged();
        let mut app = app_with(file.bytes());
        let shown = screen_sized(&mut app, 120, 30);
        let tabs = " Details  Matches 0  Anomalies 5  Changes 0";
        assert!(shown.lines().any(|l| l == tabs), "{shown}");
        // The focus follows when it is in the panel.
        for (tab, focus) in [
            (Tab::Matches, Panel::Matches),
            (Tab::Anomalies, Panel::Anomalies),
            (Tab::Changes, Panel::Changes),
            (Tab::Details, Panel::Fields),
        ] {
            keys(&mut app, "]");
            assert_eq!((app.screen.tab, app.focus), (tab, focus));
        }
        keys(&mut app, "[[[");
        assert_eq!(app.focus, Panel::Matches);
        assert!(screen_sized(&mut app, 120, 30).contains("│ No search: / to start one"));
    }

    #[test]
    fn matches_tab_goes_through_the_matches() {
        let file = sample();
        let mut app = app(file.bytes());
        type_search(&mut app, "sf:PTX");
        app.show(Panel::Matches);
        let hits = app.search.as_ref().unwrap().hits.clone();
        let screen = screen_sized(&mut app, 120, 24);
        assert!(
            screen.contains(" Details  Matches 6  Anomalies 0 "),
            "{screen}"
        );
        assert!(
            screen.contains(&format!(
                "│●{:>11X}  PTX  #1   Presentation Text Data",
                hits[1].range.start
            )),
            "{screen}"
        );
        // Moving selects the match, its record and the hex cursor on it.
        app.handle_key(KeyCode::Char('j'));
        assert_eq!(app.search.as_ref().unwrap().current, Some(1));
        assert_eq!(app.current_record(), hits[1].rec);
        app.handle_key(KeyCode::Char('G'));
        assert_eq!(app.search.as_ref().unwrap().current, Some(5));
        // Enter goes to the match, even after the records moved.
        app.focus = Panel::List;
        app.handle_key(KeyCode::Char('g'));
        app.focus = Panel::Matches;
        app.handle_key(KeyCode::Enter);
        assert_eq!((app.screen.view, app.focus), (View::Records, Panel::List));
        assert_eq!(app.current_record(), hits[5].rec);
        assert_eq!(detail(&app).cursor, hits[5].range.start);
    }

    #[test]
    fn anomalies_tab_lists_index_anomalies() {
        let file = damaged();
        let mut app = app_with(file.bytes());
        app.show(Panel::Anomalies);
        let screen = screen_sized(&mut app, 120, 24);
        assert!(
            screen.contains("│ 1 invalid length, 2 missing End, 2 unrecognized bytes"),
            "{screen}"
        );
        assert!(
            screen.contains("!! 7 unrecognized bytes skipped"),
            "{screen}"
        );
        // Before the first anomaly, none is selected; moving selects its row.
        assert_eq!(app.rows.anomaly_up_to(app.selected), None);
        app.handle_key(KeyCode::Char('j'));
        assert_eq!(app.selected, app.rows.row_of_anomaly(0));
        app.handle_key(KeyCode::Char('j'));
        assert_eq!(app.selected, app.rows.row_of_anomaly(1));
        assert_eq!(app.rows.anomaly_up_to(app.selected), Some(1));
        // Enter goes to it, the record after it being the one shown.
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.focus, Panel::List);
        let rec = app.current_record().unwrap() as usize;
        assert_eq!(rec, app.rows.record_at(app.rows.row_of_anomaly(1)));
    }

    #[test]
    fn star_searches_the_type_of_the_selected_record() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        app.focus = Panel::List;
        let nop = registry::sf_by_acronym("NOP").unwrap().id;
        let nops: Vec<u32> = (0..app.index.records.len() as u32)
            .filter(|&r| app.index.records[r as usize].id == nop)
            .collect();
        assert!(nops.len() > 1);
        select(&mut app, "NOP");
        app.handle_key(KeyCode::Char('*'));
        let search = app.search.as_ref().unwrap();
        assert_eq!(search.input, "sf:NOP");
        assert_eq!(search.hits.len(), nops.len());
        // As vim's `*`: on to the next one.
        assert_eq!(app.current_record(), Some(nops[1]));

        assert_eq!(type_query(SfId([0xD3, 0xA8, 0xAF])), "sf:BPG");
        assert_eq!(type_query(SfId([0xD3, 0xB1, 0x8A])), "sf:MCF-1");
        assert_eq!(type_query(SfId([0xD3, 0x01, 0x02])), "sf:D30102");
        assert_eq!(type_query(SfId::LINE_DATA), "sf:000000");
    }

    #[test]
    fn star_finds_line_data() {
        let file = sample_named("sample-rdw.afp");
        let mut app = app(file.bytes());
        let lines = app
            .index
            .records
            .iter()
            .filter(|r| r.is_line_data())
            .count();
        let line = app
            .index
            .records
            .iter()
            .position(|r| r.is_line_data())
            .unwrap();
        app.selected = app.rows.row_of_record(line);
        app.handle_key(KeyCode::Char('*'));
        let search = app.search.as_ref().unwrap();
        assert_eq!(search.input, "sf:000000");
        assert_eq!(search.hits.len(), lines);
    }

    #[test]
    fn m_goes_to_the_matches_and_back() {
        let file = sample();
        let mut app = app(file.bytes());
        type_search(&mut app, "sf:PTX");
        // Over any center.
        app.set_view(View::Summary);
        app.handle_key(KeyCode::Char('m'));
        assert_eq!(
            (app.screen.view, app.focus),
            (View::Summary, Panel::Matches)
        );
        app.show(Panel::Hex);
        app.handle_key(KeyCode::Char('m'));
        assert_eq!(
            (app.screen.view, app.focus),
            (View::Records, Panel::Matches)
        );
        // The center follows; m goes back to it, the matches still shown.
        app.handle_key(KeyCode::Char('j'));
        let rec = app.current_record();
        app.handle_key(KeyCode::Char('m'));
        assert_eq!((app.focus, app.screen.tab), (Panel::List, Tab::Matches));
        assert_eq!(app.current_record(), rec);
        assert_eq!(rec, app.search.as_ref().unwrap().hits[1].rec);
    }

    #[test]
    fn changes_are_listed_and_restored() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        for acronym in ["TLE", "NOP"] {
            select(&mut app, acronym);
            keys(&mut app, "d");
        }
        app.show(Panel::Changes);
        let shown = screen_sized(&mut app, 120, 30);
        assert!(shown.contains("Changes 2"), "{shown}");
        assert!(shown.contains("│ - TLE CustomerId = 0001"), "{shown}");
        // The center follows, and U takes back the one selected.
        keys(&mut app, "gj");
        assert_eq!(acronym(&app), "NOP");
        keys(&mut app, "k");
        assert_eq!(acronym(&app), "TLE");
        keys(&mut app, "U");
        assert_eq!(app.edits.len(), 1);
        app.handle_key(KeyCode::Enter);
        assert_eq!((app.focus, acronym(&app)), (Panel::List, "NOP"));
        app.show(Panel::Changes);
        keys(&mut app, "U");
        assert!(screen(&mut app).contains("No change (e: edit"));
    }

    #[test]
    fn matches_show_page_context_and_counts() {
        let file = sample();
        let mut app = app(file.bytes());
        app.set_view(View::Records);
        type_search(&mut app, "sample");
        app.handle_key(KeyCode::Char('m'));
        let screen = screen_sized(&mut app, 120, 46);
        for expected in [
            " Details  Matches 15  Anomalies 0  Changes 0",
            // Counts by type, most first.
            "│ 3 PTX, 2 MPO, 2 IPO, 2 NOP, 1 BPS,",
            // Resources have no page; the match in its text, introducer left out.
            "│●         39  BPS       S1SAMPLE ",
            "│●      C320E  NOP  #1   afpeek sample generated by Ap",
        ] {
            assert!(screen.contains(expected), "{expected}\n{screen}");
        }
        // Record queries show the type's name; hex shows the bytes around.
        type_search(&mut app, "x:D3A8AF");
        let screen = screen_sized(&mut app, 120, 46);
        assert!(
            screen.contains("│●      C41BF  BPG  #2   5A 00 10 D3 A8 AF 00 00 00 D7"),
            "{screen}"
        );
        // Partial while searching, truncated at the maximum.
        app.search.as_mut().unwrap().progress.done = 0;
        assert!(screen_sized(&mut app, 120, 46).contains("  Matches 4…  "));
        app.config.max_matches = 2;
        type_search(&mut app, "sample");
        assert!(screen_sized(&mut app, 120, 46).contains("  Matches 2+  "));
    }
}
