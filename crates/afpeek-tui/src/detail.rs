//! The selected record: hex view with labeled boxes, decoded parts, info sheet.
//! The hex cursor and the selected part follow each other.

use std::{borrow::Cow, ops::Range};

use crate::view::{TextScroll, scroll_indicator};
use afpeek_core::{
    CodePage, Decoded, Part, PartDef, Record, Role, Value, decode_in,
    registry::{
        Spec, SpecDoc, goca,
        syntax::{INTRODUCER_SPEC, PADDING_SPEC},
    },
};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, List, ListState, Paragraph, Wrap},
};

/// Bytes per hex row: a multiple of 8 filling the width, at least 8.
fn bytes_per_row(width: u16) -> usize {
    // Offset column (12), then 3 columns per byte, a space and 1 per text character.
    let fit = usize::from(width.saturating_sub(2 + 12 + 1)) / 4;
    (fit / 8 * 8).max(8)
}

/// How the hex view's text column reads bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextColumn {
    Ebcdic(CodePage),
    Ascii,
}

impl TextColumn {
    pub fn name(self) -> &'static str {
        match self {
            TextColumn::Ebcdic(cp) => cp.name(),
            TextColumn::Ascii => "ASCII",
        }
    }

    /// The other one, keeping `cp` for EBCDIC.
    pub fn toggled(self, cp: CodePage) -> Self {
        match self {
            TextColumn::Ebcdic(_) => TextColumn::Ascii,
            TextColumn::Ascii => TextColumn::Ebcdic(cp),
        }
    }

    /// The byte reading as `c`, if any.
    pub fn encode(self, c: char) -> Option<u8> {
        match self {
            TextColumn::Ebcdic(cp) => cp.encode(c),
            TextColumn::Ascii => u8::try_from(c).ok().filter(u8::is_ascii),
        }
    }

    /// Printable character for `byte`, `·` otherwise.
    pub fn char(self, byte: u8) -> char {
        let c = match self {
            TextColumn::Ebcdic(cp) => cp.char(byte),
            TextColumn::Ascii if byte.is_ascii() => char::from(byte),
            TextColumn::Ascii => '\0',
        };
        if c.is_control() { '·' } else { c }
    }
}

/// A leaf part as drawn in the hex view.
struct Leaf {
    range: Range<u64>,
    color: Color,
    label: Cow<'static, str>,
}

pub struct Detail {
    /// Index of the record in the index.
    pub rec: usize,
    /// Records indexed when it was decoded: the last one may depend on the next.
    pub seen: usize,
    pub decoded: Decoded,
    range: Range<u64>,
    /// The record as changed, when it was, and what decoding it needs: offsets are
    /// then in these bytes, and shown from `base` (which wraps below 0) so that the
    /// record is where it is in the file.
    edited: Option<Vec<u8>>,
    base: u64,
    leaves: Vec<Leaf>,
    /// Selected part, as an index in [`Decoded::flatten`].
    pub selected: usize,
    pub cursor: u64,
    hex_top: usize,
    /// Search matches in this record, highlighted.
    pub hits: Vec<Range<u64>>,
    /// Bytes per hex row, set from the width at each draw.
    row_len: usize,
    parts_top: usize,
    /// Scroll of the info sheet, back to the top when the part changes.
    pub info_scroll: TextScroll,
}

impl Detail {
    /// Decodes `records[rec]`, with its neighbours for data split over records.
    /// The record is at `offset` in the file. `edited` stands for the record, if it was changed: bytes, the records in
    /// them, and which one it is ([`Edits::in_context`](afpeek_core::Edits)).
    pub fn new(
        data: &[u8],
        records: &[Record],
        rec: usize,
        offset: u64,
        edited: Option<(Vec<u8>, Vec<Record>, usize)>,
        cp: CodePage,
    ) -> Self {
        let seen = records.len();
        let index = rec;
        let (data, records, rec, base) = match &edited {
            Some((bytes, around, at)) => {
                let base = offset.wrapping_sub(around[*at].offset);
                (&bytes[..], &around[..], *at, base)
            }
            None => (data, records, rec, 0),
        };
        let record = &records[rec];
        let decoded = decode_in(data, records, rec, cp);
        let range = record.offset.min(data.len() as u64)..record.end().min(data.len() as u64);
        let leaves = leaves(&decoded);
        // Start on the first field after the introducer, if any.
        let selected = decoded
            .flatten()
            .iter()
            .position(|&(depth, p)| {
                depth == 0 && !matches!(p.role, Role::Prefix | Role::Introducer)
            })
            .unwrap_or(0);
        let mut detail = Self {
            rec: index,
            seen,
            decoded,
            range,
            edited: edited.map(|(bytes, ..)| bytes),
            base,
            leaves,
            selected: 0,
            cursor: 0,
            hex_top: 0,
            hits: Vec::new(),
            row_len: 16,
            parts_top: 0,
            info_scroll: TextScroll::default(),
        };
        detail.select(selected);
        detail
    }

    /// The cursor's offset in the file.
    pub fn position(&self) -> u64 {
        self.base.wrapping_add(self.cursor)
    }

    /// The cursor's offset in the record.
    pub fn in_record(&self) -> u64 {
        self.cursor - self.range.start.min(self.cursor)
    }

    /// Moves the cursor to an offset in the file.
    pub fn go_to(&mut self, offset: u64) {
        self.set_cursor(offset.wrapping_sub(self.base));
    }

    /// Moves the cursor to an offset in the record.
    pub fn go_to_byte(&mut self, at: u64) {
        self.set_cursor(self.range.start + at);
    }

    fn len(&self) -> usize {
        self.decoded.flatten().len()
    }

    /// Selects a part and moves the cursor to its start.
    pub fn select(&mut self, i: usize) {
        let flat = self.decoded.flatten();
        let Some(&(_, part)) = flat.get(i.min(flat.len().saturating_sub(1))) else {
            return;
        };
        self.cursor = part.range.start;
        self.set_selected(i.min(flat.len() - 1));
    }

    fn set_selected(&mut self, i: usize) {
        if i != self.selected {
            self.selected = i;
            self.info_scroll = TextScroll::default();
        }
    }

    /// Moves the cursor and selects the innermost part under it.
    pub fn set_cursor(&mut self, offset: u64) {
        if self.range.is_empty() {
            return;
        }
        self.cursor = offset.clamp(self.range.start, self.range.end - 1);
        let flat = self.decoded.flatten();
        if let Some(i) = flat
            .iter()
            .rposition(|(_, p)| p.range.contains(&self.cursor))
        {
            self.set_selected(i);
        }
    }

    pub fn parts_key(&mut self, code: KeyCode) {
        let last = self.len().saturating_sub(1);
        let sel = self.selected;
        let next = match code {
            KeyCode::Down | KeyCode::Char('j') => sel + 1,
            KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
            KeyCode::PageDown => sel + 10,
            KeyCode::PageUp => sel.saturating_sub(10),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => last,
            _ => return,
        };
        self.select(next.min(last));
    }

    pub fn hex_key(&mut self, code: KeyCode) {
        let row = self.row_len as i64;
        let delta = match code {
            KeyCode::Right | KeyCode::Char('l') => 1,
            KeyCode::Left | KeyCode::Char('h') => -1,
            KeyCode::Down | KeyCode::Char('j') => row,
            KeyCode::Up | KeyCode::Char('k') => -row,
            KeyCode::PageDown => 8 * row,
            KeyCode::PageUp => -8 * row,
            KeyCode::Home | KeyCode::Char('g') => i64::MIN / 2,
            KeyCode::End | KeyCode::Char('G') => i64::MAX / 2,
            _ => return,
        };
        let target = (self.cursor as i64).saturating_add(delta).max(0) as u64;
        self.set_cursor(target);
    }

    pub fn selected_part(&self) -> Option<&Part> {
        self.decoded.flatten().get(self.selected).map(|&(_, p)| p)
    }

    pub fn draw_hex(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        block: Block,
        data: &[u8],
        text: TextColumn,
        boxes: bool,
    ) {
        let edited = self.edited.take();
        let data = edited.as_deref().unwrap_or(data);
        self.row_len = bytes_per_row(area.width);
        let row_len = self.row_len as u64;
        let rows = (self.range.end - self.range.start).div_ceil(row_len) as usize;
        // Bytes, then the boxes under them, if any.
        let row_height = 1 + usize::from(boxes);
        let visible = (area.height.saturating_sub(2) as usize / row_height).max(1);
        let cursor_row = ((self.cursor - self.range.start.min(self.cursor)) / row_len) as usize;
        self.hex_top = self
            .hex_top
            .clamp(cursor_row.saturating_sub(visible - 1), cursor_row)
            .min(rows.saturating_sub(visible));
        let selected = self
            .selected_part()
            .map(|p| p.range.clone())
            .unwrap_or(0..0);

        let mut lines = Vec::new();
        for row in self.hex_top..(self.hex_top + visible).min(rows) {
            let start = self.range.start + row as u64 * row_len;
            let end = (start + row_len).min(self.range.end);
            lines.push(self.byte_line(data, text, start..end, &selected));
            if boxes {
                lines.push(self.box_line(start..end));
            }
        }
        let block = scroll_indicator(block, self.hex_top, visible, rows);
        frame.render_widget(Paragraph::new(lines).block(block), area);
        self.edited = edited;
    }

    fn leaf_at(&self, offset: u64) -> Option<&Leaf> {
        let i = self.leaves.partition_point(|l| l.range.end <= offset);
        self.leaves.get(i).filter(|l| l.range.contains(&offset))
    }

    fn byte_line(
        &self,
        data: &[u8],
        text_column: TextColumn,
        row: Range<u64>,
        selected: &Range<u64>,
    ) -> Line<'static> {
        let mut spans = vec![
            Span::from(format!("{:>10X}  ", self.base.wrapping_add(row.start))).fg(Color::DarkGray),
        ];
        let mut text = Vec::new();
        for off in row.clone() {
            let byte = data[off as usize];
            let hit = self.hits.iter().any(|h| h.contains(&off));
            // Same marks in both columns. The cursor inverts the terminal's own
            // colors: nothing else does, so it shows on any palette, where bold or
            // underline may not (Windows consoles).
            let mark = |base: Style| {
                if off == self.cursor {
                    Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                } else if hit {
                    Style::new().bg(Color::Yellow).fg(Color::Black)
                } else if selected.contains(&off) {
                    Style::new().bg(Color::DarkGray).fg(Color::White)
                } else {
                    base
                }
            };
            let color = self.leaf_at(off).map_or(Color::Reset, |l| l.color);
            spans.push(Span::styled(
                format!("{byte:02X}"),
                mark(Style::new().fg(color)),
            ));
            spans.push(Span::from(" "));
            text.push(Span::styled(
                text_column.char(byte).to_string(),
                mark(Style::new().fg(Color::DarkGray)),
            ));
        }
        let pad = 3 * (self.row_len - (row.end - row.start) as usize);
        spans.push(Span::from(" ".repeat(pad + 1)));
        spans.extend(text);
        Line::from(spans)
    }

    /// `└─label─┘` under each leaf's bytes; open ends where a leaf spans rows.
    fn box_line(&self, row: Range<u64>) -> Line<'static> {
        let mut spans = vec![Span::from(" ".repeat(12))];
        let first = self.leaves.partition_point(|l| l.range.end <= row.start);
        for leaf in self.leaves[first..]
            .iter()
            .take_while(|l| l.range.start < row.end)
        {
            let start = leaf.range.start.max(row.start);
            let end = leaf.range.end.min(row.end);
            let width = 3 * (end - start) as usize - 1;
            let opens = leaf.range.start >= row.start;
            let closes = leaf.range.end <= row.end;
            let mut text = String::with_capacity(width);
            text.push(if opens { '└' } else { '─' });
            if width >= 2 {
                let inner = width - 2;
                let label: String = if opens {
                    leaf.label.chars().take(inner).collect()
                } else {
                    String::new()
                };
                text.push_str(&label);
                text.extend(std::iter::repeat_n('─', inner - label.chars().count()));
                text.push(if closes { '┘' } else { '─' });
            }
            spans.push(Span::from(text).fg(leaf.color));
            spans.push(Span::from(" "));
        }
        Line::from(spans)
    }

    pub fn draw_parts(&mut self, frame: &mut Frame, area: Rect, block: Block) {
        let flat = self.decoded.flatten();
        let height = (area.height.saturating_sub(2) as usize).max(1);
        self.parts_top = self
            .parts_top
            .clamp(self.selected.saturating_sub(height - 1), self.selected)
            .min(flat.len().saturating_sub(height));
        let end = (self.parts_top + height).min(flat.len());
        let items: Vec<Line> = flat[self.parts_top..end]
            .iter()
            .map(|&(depth, p)| {
                let mut line = Line::from("  ".repeat(depth));
                let style = match p.role {
                    Role::Unparsed => Style::new().fg(Color::Red),
                    Role::Field => Style::new(),
                    _ => Style::new().bold(),
                };
                line.push_span(Span::styled(p.label.to_string(), style));
                let value = match p.value_text() {
                    v if v.is_empty() => summary(p),
                    v => v,
                };
                if !value.is_empty() {
                    line.push_span(Span::from(format!("  {value}")).fg(Color::Cyan));
                }
                line
            })
            .collect();
        let block = scroll_indicator(block, self.parts_top, height, flat.len());
        let list = List::new(items)
            .block(block)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut state = ListState::default().with_selected(Some(self.selected - self.parts_top));
        frame.render_stateful_widget(list, area, &mut state);
    }

    /// What the references say about the selected part, and the record's anomalies.
    pub fn info(&self) -> Vec<Line<'static>> {
        let flat = self.decoded.flatten();
        let Some(&(depth, part)) = flat.get(self.selected) else {
            return Vec::new();
        };
        // Ancestors, innermost first.
        let mut ancestors = Vec::new();
        let mut level = depth;
        for &(d, p) in flat[..self.selected].iter().rev() {
            if d < level {
                ancestors.push(p);
                level = d;
            }
        }

        let size = match part.len() {
            1 => "1 byte".to_owned(),
            n => format!("{n} bytes"),
        };
        let mut lines = vec![Line::from(vec![
            Span::from(part.label.to_string()).bold(),
            Span::from(format!(
                "  {:X}–{:X}, {size}",
                self.base.wrapping_add(part.range.start),
                self.base.wrapping_add(part.range.end.saturating_sub(1))
            ))
            .fg(Color::DarkGray),
        ])];
        match part.def {
            PartDef::Field(def) => {
                let presence = if def.mandatory {
                    "mandatory"
                } else {
                    "optional"
                };
                let ty = def.ty.name();
                let ty = if ty.is_empty() {
                    String::new()
                } else {
                    format!("{ty}, ")
                };
                lines.push(Line::from(format!(
                    "Offset {}, {ty}{presence}",
                    def.offsets()
                )));
                lines.push(Line::from(def.meaning));
            }
            PartDef::Triplet(def) => {
                lines.push(Line::from(format!("Triplet, {:?}", def.status)));
            }
            PartDef::Sequence(def) if def.spec.doc == SpecDoc::Ptoca => {
                let chained = match part.children.first() {
                    Some(c) if c.label == "LENGTH" => "chained",
                    _ => "unchained",
                };
                lines.push(Line::from(format!(
                    "Control sequence X'{:02X}', {chained}",
                    def.code
                )));
            }
            PartDef::Sequence(def) if def.spec.doc == SpecDoc::Goca => {
                let is_parameter = goca::gdd_parameter(def.code as u8)
                    .is_some_and(|p| def.code <= 0xFF && std::ptr::eq(p, def));
                let line = if std::ptr::eq(def, &goca::BEGIN_SEGMENT) {
                    "Begin Segment command, followed by SEGL bytes of orders".to_owned()
                } else if is_parameter {
                    format!("GDD self-identifying parameter X'{:02X}'", def.code)
                } else if def.code > 0xFF {
                    format!("Drawing order X'{:04X}', extended format", def.code)
                } else {
                    let format = goca::Format::of(def.code as u8).name();
                    format!("Drawing order X'{:02X}', {format} format", def.code)
                };
                lines.push(Line::from(line));
            }
            PartDef::Sequence(def) if def.spec.doc == SpecDoc::Bcoca => {
                let line = if def.acronym.is_empty() {
                    format!("Special functions, bar code type X'{:02X}'", def.code)
                } else {
                    "BCOCA data structure".to_owned()
                };
                lines.push(Line::from(line));
            }
            PartDef::Sequence(def) if def.spec.doc == SpecDoc::Modca => {
                lines.push(Line::from(format!("Keyword X'{:02X}'", def.code)));
            }
            PartDef::Sequence(def) => {
                let format = if def.code > 0xFF { "extended" } else { "long" };
                lines.push(Line::from(format!("Self-defining field, {format} format")));
            }
            PartDef::None => {}
        }
        if let Value::Bits { fields, .. } = &part.value {
            for b in fields {
                let bits = match b.def.width {
                    1 => format!("bit {}", b.def.first),
                    w => format!("bits {}–{}", b.def.first, b.def.first + w - 1),
                };
                let value = format!("{:0w$b}", b.value, w = usize::from(b.def.width));
                let meaning = b.meaning.unwrap_or("?");
                lines.push(Line::from(format!(
                    "  {bits} {}: B'{value}' {meaning}",
                    b.def.name
                )));
            }
        }
        if let Some(spec) = self.spec(part, &ancestors) {
            lines.push(
                Line::from(format!("{}, p. {}", spec.doc.title(), spec.page)).fg(Color::DarkGray),
            );
        }
        for a in &self.decoded.anomalies {
            lines.push(
                Line::from(format!(
                    "! {:X} {}",
                    self.base.wrapping_add(a.offset),
                    a.kind
                ))
                .fg(Color::Red),
            );
        }
        lines
    }

    /// Where the part is defined: its triplet, the introducer, the padding or the field.
    fn spec(&self, part: &Part, ancestors: &[&Part]) -> Option<Spec> {
        for p in std::iter::once(part).chain(ancestors.iter().copied()) {
            match (p.role, p.def) {
                (_, PartDef::Triplet(def)) => return Some(def.spec),
                (_, PartDef::Sequence(def)) => return Some(def.spec),
                (Role::Introducer | Role::Extension, _) => return Some(INTRODUCER_SPEC),
                (Role::Padding, _) => return Some(PADDING_SPEC),
                (Role::Prefix, _) => return None,
                _ => {}
            }
        }
        self.decoded.def.map(|d| d.spec)
    }

    pub fn draw_info(&mut self, frame: &mut Frame, area: Rect, block: Block) {
        let info = Paragraph::new(self.info()).wrap(Wrap { trim: false });
        self.info_scroll.render(frame, area, block, info);
    }
}

/// Text values found inside a triplet or a group, such as the name an FQN carries.
fn summary(part: &Part) -> String {
    fn walk<'a>(parts: &'a [Part], out: &mut Vec<&'a str>) {
        for p in parts {
            if let Value::Text(t) = &p.value {
                out.push(t);
            }
            walk(&p.children, out);
        }
    }
    let mut texts = Vec::new();
    walk(&part.children, &mut texts);
    texts
        .iter()
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Leaves with their box color: the innermost triplet, group or other non-field
/// part gives the hue, and neighbours of the same hue alternate shades.
fn leaves(decoded: &Decoded) -> Vec<Leaf> {
    fn walk(
        parts: &[Part],
        context: Option<Role>,
        out: &mut Vec<(Range<u64>, Role, Cow<'static, str>)>,
    ) {
        for p in parts {
            let role = match (p.role, context) {
                (Role::Field, Some(c)) => c,
                (r, _) => r,
            };
            if p.children.is_empty() {
                out.push((p.range.clone(), role, p.label.clone()));
            } else {
                walk(&p.children, Some(role), out);
            }
        }
    }
    let mut raw = Vec::new();
    walk(&decoded.parts, None, &mut raw);
    let mut leaves = Vec::with_capacity(raw.len());
    let mut previous: Option<(Role, bool)> = None;
    for (range, role, label) in raw {
        let light = matches!(previous, Some((r, light)) if r == role && !light);
        previous = Some((role, light));
        let [dark, bright] = colors(role);
        leaves.push(Leaf {
            range,
            color: if light { bright } else { dark },
            label,
        });
    }
    leaves
}

fn colors(role: Role) -> [Color; 2] {
    match role {
        Role::Prefix | Role::Padding => [Color::DarkGray, Color::Gray],
        Role::Introducer | Role::Extension => [Color::Blue, Color::LightBlue],
        Role::Sequence => [Color::Magenta, Color::LightMagenta],
        Role::Text => [Color::White, Color::Gray],
        Role::Field => [Color::Green, Color::LightGreen],
        Role::Triplet => [Color::Yellow, Color::LightYellow],
        Role::Group => [Color::Cyan, Color::LightCyan],
        Role::Unparsed => [Color::Red, Color::LightRed],
    }
}
