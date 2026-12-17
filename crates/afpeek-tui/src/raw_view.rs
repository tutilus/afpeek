//! The whole file in hex, from its first byte, whatever its structure (view `4`),
//! and the typing of bytes in it.

use std::ops::Range;

use afpeek_core::{Index, RawEdits, SfLayout, raw::Byte, registry};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use crate::{detail::TextColumn, view::scroll_indicator};

#[derive(Debug)]
pub struct RawView {
    pub edits: RawEdits,
    /// In the result of the edits, its end included to add bytes there.
    cursor: u64,
    /// First row shown.
    top: u64,
    /// Bytes per row and rows, set at each draw.
    row_len: u64,
    height: u64,
    /// Keys type bytes rather than move.
    pub typing: bool,
    /// In the text column rather than in hex.
    text: bool,
    /// The first digit of the byte at the cursor was typed, the second is next.
    second: bool,
}

/// What is needed to draw, besides the view.
pub struct Shown<'a> {
    pub data: &'a [u8],
    pub index: &'a Index,
    /// Bytes of the file indexed so far.
    pub indexed: u64,
    pub column: TextColumn,
    /// Matches in the file.
    pub hits: &'a dyn Fn(Range<u64>) -> Vec<Range<u64>>,
}

impl RawView {
    pub fn new(len: u64) -> Self {
        Self {
            edits: RawEdits::new(len),
            cursor: 0,
            top: 0,
            row_len: 16,
            height: 1,
            typing: false,
            text: false,
            second: false,
        }
    }

    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Offset in the file of the byte under the cursor.
    pub fn origin(&self) -> Option<u64> {
        self.edits.origin(self.cursor)
    }

    /// Moves to an offset of the result.
    pub fn go_to(&mut self, at: u64) {
        self.cursor = at.min(self.last());
        self.second = false;
    }

    /// Moves to an offset of the file.
    pub fn go_to_origin(&mut self, offset: u64) {
        self.go_to(self.edits.position(offset));
    }

    /// Last place for the cursor: past the end only to add bytes.
    fn last(&self) -> u64 {
        let len = self.edits.len();
        if self.typing {
            len
        } else {
            len.saturating_sub(1)
        }
    }

    /// Moves the cursor; returns whether `code` is one of these keys.
    pub fn move_key(&mut self, code: KeyCode) -> bool {
        let (row, page) = (
            self.row_len,
            self.row_len * self.height.max(2) - self.row_len,
        );
        let at = self.cursor;
        let to = match code {
            KeyCode::Right | KeyCode::Char('l') => at + 1,
            KeyCode::Left | KeyCode::Char('h') => at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') if at + row <= self.last() => at + row,
            KeyCode::Down | KeyCode::Char('j') => at,
            KeyCode::Up | KeyCode::Char('k') if at >= row => at - row,
            KeyCode::Up | KeyCode::Char('k') => at,
            KeyCode::PageDown => at + page,
            KeyCode::PageUp => at.saturating_sub(page),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => u64::MAX,
            _ => return false,
        };
        self.go_to(to);
        true
    }

    /// A key while typing. `Err` says why it did nothing.
    pub fn type_key(
        &mut self,
        code: KeyCode,
        data: &[u8],
        column: TextColumn,
    ) -> Result<(), String> {
        let second = std::mem::take(&mut self.second);
        let at = self.cursor;
        let replace = |view: &mut Self, byte: u8, continued: bool| {
            view.edits.splice(at, 1, &[byte], continued);
        };
        match code {
            KeyCode::Esc | KeyCode::Enter => {
                self.typing = false;
                self.go_to(at);
            }
            KeyCode::Tab | KeyCode::BackTab => self.text = !self.text,
            KeyCode::Insert => self.edits.splice(at, 0, &[0], false),
            KeyCode::Delete => self.edits.splice(at, 1, &[], false),
            KeyCode::Backspace if at > 0 => {
                self.edits.splice(at - 1, 1, &[], false);
                self.go_to(at - 1);
            }
            KeyCode::Char(c) if self.text => {
                let byte = column.encode(c);
                let byte = byte.ok_or_else(|| format!("{c:?} has no code in {}", column.name()))?;
                replace(self, byte, false);
                self.go_to(at + 1);
            }
            KeyCode::Char('i') => self.edits.splice(at, 0, &[0], false),
            KeyCode::Char('o') => {
                let after = (at + 1).min(self.edits.len());
                self.edits.splice(after, 0, &[0], false);
                self.go_to(after);
            }
            KeyCode::Char('x') => self.edits.splice(at, 1, &[], false),
            KeyCode::Char('u') => match self.edits.undo() {
                Some(at) => self.go_to(at),
                None => return Err("Nothing to undo".to_owned()),
            },
            KeyCode::Char(c) => {
                let Some(digit) = c.to_digit(16) else {
                    return Ok(());
                };
                let digit = digit as u8;
                let now = self.edits.read(data, at..at + 1);
                let now = now.first().map(|b| b.value);
                if second {
                    replace(self, now.unwrap_or(0) & 0xF0 | digit, true);
                    self.go_to(at + 1);
                } else {
                    replace(self, digit << 4 | now.unwrap_or(0) & 0x0F, false);
                    self.second = true;
                }
            }
            code => {
                self.move_key(code);
            }
        }
        Ok(())
    }

    pub fn hint(&self) -> &'static str {
        match (self.text, self.second) {
            (true, _) => "type text  Ins Del: insert, remove  Tab: hex  Esc: stop typing",
            (false, true) => "type the second digit",
            (false, false) => {
                "0-9 a-f: replace  i o x: insert, append, remove  u: undo  Tab: text  Esc: stop"
            }
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, block: Block, shown: &Shown) {
        let inner = u64::from(area.width.saturating_sub(2));
        // Offset (12), 3 columns per byte, a space, 1 per character.
        self.row_len = (inner.saturating_sub(13) / 4 / 8 * 8).max(8);
        self.height = u64::from(area.height.saturating_sub(2)).max(1);
        let rows = (self.last() / self.row_len) + 1;
        let row = self.cursor / self.row_len;
        // After a jump, what follows shows below the cursor.
        let near = self.top.saturating_sub(1)..=self.top + self.height;
        if !near.contains(&row) {
            self.top = row.saturating_sub(self.height / 3);
        }
        self.top = self
            .top
            .clamp(row.saturating_sub(self.height - 1), row)
            .min(rows.saturating_sub(self.height));
        let start = self.top * self.row_len;
        let end = start + self.height * self.row_len;
        let bytes = self.edits.read(shown.data, start..end);
        let kinds = kinds(&bytes, shown);
        let room = inner.saturating_sub(13 + 4 * self.row_len) as usize;

        let mut lines = Vec::new();
        for r in 0..self.height.min(rows - self.top) {
            let first = (r * self.row_len) as usize;
            let range = first.min(bytes.len())..(first + self.row_len as usize).min(bytes.len());
            let offset = start + first as u64;
            let mut hex = vec![Span::from(format!("{offset:>10X}  ")).fg(Color::DarkGray)];
            let mut text = Vec::new();
            let mut names = Vec::new();
            for i in range.clone() {
                let style = |base: Style| match offset + (i - range.start) as u64 {
                    at if at == self.cursor => {
                        Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                    }
                    _ if kinds[i].hit => Style::new().bg(Color::Yellow).fg(Color::Black),
                    _ => base,
                };
                let color = kinds[i].color;
                hex.push(Span::styled(
                    format!("{:02X}", bytes[i].value),
                    style(Style::new().fg(color)),
                ));
                hex.push(Span::from(" "));
                // Added and stray bytes show in both columns.
                let plain = match color {
                    Color::Green | Color::Red => color,
                    _ => Color::DarkGray,
                };
                text.push(Span::styled(
                    shown.column.char(bytes[i].value).to_string(),
                    style(Style::new().fg(plain)),
                ));
                names.extend(kinds[i].begins);
            }
            let mut missing = self.row_len as usize - range.len();
            if self.cursor == offset + range.len() as u64 && missing > 0 {
                // Where bytes would be added.
                hex.push(Span::from("  ").add_modifier(Modifier::REVERSED));
                hex.push(Span::from(" "));
                missing -= 1;
            }
            hex.push(Span::from(" ".repeat(3 * missing + 1)));
            hex.extend(text);
            if room > 4 && !names.is_empty() {
                let pad = self.row_len as usize - range.len() + 2;
                let names: String = names.join(" ").chars().take(room - 2).collect();
                hex.push(Span::from(" ".repeat(pad)));
                hex.push(Span::from(names).fg(Color::Blue));
            }
            lines.push(Line::from(hex));
        }
        let block = scroll_indicator(
            block,
            self.top as usize,
            self.height as usize,
            rows as usize,
        );
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }
}

/// What a byte is, to show it.
struct Kind {
    color: Color,
    hit: bool,
    /// Type of the record it begins.
    begins: Option<&'static str>,
}

/// Records begin in blue (prefix and introducer), bytes in none are red, those
/// added green.
fn kinds(bytes: &[Byte], shown: &Shown) -> Vec<Kind> {
    let origins = bytes.iter().filter_map(|b| b.origin);
    let (first, last) = (origins.clone().min(), origins.max());
    let hits = match (first, last) {
        (Some(first), Some(last)) => (shown.hits)(first..last + 1),
        _ => Vec::new(),
    };
    let records = &shown.index.records;
    let mut rec = first.map_or(0, |f| records.partition_point(|r| r.end() <= f));
    let mut layout: Option<(usize, Range<u64>)> = None;
    bytes
        .iter()
        .map(|b| {
            let Some(offset) = b.origin else {
                return Kind {
                    color: Color::Green,
                    hit: false,
                    begins: None,
                };
            };
            while records.get(rec).is_some_and(|r| r.end() <= offset) {
                rec += 1;
            }
            let hit = hits.iter().any(|h| h.contains(&offset));
            let current = records.get(rec).filter(|r| r.offset <= offset);
            let Some(r) = current else {
                // Not a record, unless it is still to be indexed.
                let known = offset < shown.indexed;
                return Kind {
                    color: if known { Color::Red } else { Color::Reset },
                    hit,
                    begins: None,
                };
            };
            if layout.as_ref().is_none_or(|(i, _)| *i != rec) {
                let head = match r.is_line_data() {
                    true => r.offset..r.offset + u64::from(r.prefix),
                    false => r.offset..SfLayout::compute(shown.data, r).0.introducer.end,
                };
                layout = Some((rec, head));
            }
            let in_head = layout.as_ref().is_some_and(|(_, h)| h.contains(&offset));
            let acronym = match r.is_line_data() {
                true => "LIN",
                false => registry::sf(r.id).map_or("?", |d| d.acronym),
            };
            Kind {
                color: if in_head { Color::Blue } else { Color::Reset },
                hit,
                begins: (offset == r.offset).then_some(acronym),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use afpeek_core::CodePage;

    fn values(view: &RawView, data: &[u8]) -> Vec<u8> {
        let all = view.edits.read(data, 0..u64::MAX);
        all.iter().map(|b| b.value).collect()
    }

    #[test]
    fn typing_changes_the_file_as_it_is() {
        let column = TextColumn::Ebcdic(CodePage::Cp500);
        let data = [0x11, 0x22, 0x33];
        let mut v = RawView::new(3);
        let keys = |v: &mut RawView, text: &str| {
            for c in text.chars() {
                v.type_key(KeyCode::Char(c), &data, column).unwrap();
            }
        };
        v.typing = true;
        keys(&mut v, "a5");
        assert_eq!((values(&v, &data), v.cursor), (vec![0xA5, 0x22, 0x33], 1));
        // Past the end, bytes are added.
        v.move_key(KeyCode::End);
        assert_eq!(v.cursor, 3);
        keys(&mut v, "ff0");
        assert_eq!(values(&v, &data), [0xA5, 0x22, 0x33, 0xFF, 0x00]);
        keys(&mut v, "u");
        keys(&mut v, "u");
        assert_eq!(values(&v, &data), [0xA5, 0x22, 0x33]);
        v.go_to(1);
        keys(&mut v, "xi");
        assert_eq!(values(&v, &data), [0xA5, 0x00, 0x33]);
        v.type_key(KeyCode::Tab, &data, column).unwrap();
        keys(&mut v, "Ax");
        assert_eq!(values(&v, &data), [0xA5, 0xC1, 0xA7]);
        assert!(v.type_key(KeyCode::Char('€'), &data, column).is_err());
        v.type_key(KeyCode::Backspace, &data, column).unwrap();
        assert_eq!(values(&v, &data), [0xA5, 0xC1]);
        v.type_key(KeyCode::Esc, &data, column).unwrap();
        assert!(!v.typing);
        assert_eq!(v.cursor, 1, "back on the last byte");
    }
}
