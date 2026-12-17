//! Editing the bytes of a record in the hex view (`E`): a draft, decoded as it is
//! typed, applied as one change.

use afpeek_core::{EditError, RecIdx, edit::Edited};
use crossterm::event::KeyCode;

use crate::detail::TextColumn;

#[derive(Debug)]
pub struct Draft {
    pub rec: RecIdx,
    pub edited: Edited,
    /// The first digit of the byte at the cursor was typed, the second is next.
    second: bool,
    /// Typing in the text column rather than in hex.
    pub text: bool,
    pub error: Option<String>,
}

/// What a key asks the application for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    /// The bytes changed: the cursor goes there, in the record.
    Changed(usize),
    /// A cursor key, for the hex view.
    Move,
    Apply,
    Cancel,
}

impl Draft {
    pub fn new(rec: RecIdx, edited: Edited) -> Self {
        Self {
            rec,
            edited,
            second: false,
            text: false,
            error: None,
        }
    }

    /// `at` is the cursor in the record; `column` encodes text.
    pub fn key(&mut self, code: KeyCode, at: usize, column: TextColumn) -> Action {
        self.error = None;
        let second = std::mem::take(&mut self.second);
        let result = match code {
            KeyCode::Enter => return Action::Apply,
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Tab | KeyCode::BackTab => {
                self.text = !self.text;
                return Action::None;
            }
            KeyCode::Insert => self.edited.insert(at, 0).map(|()| at),
            KeyCode::Delete => self.remove(at),
            KeyCode::Char(c) if self.text => match column.encode(c) {
                Some(byte) => self.edited.set_byte(at, byte).map(|()| at + 1),
                None => Err(EditError::Unencodable(c)),
            },
            KeyCode::Char('i') => self.edited.insert(at, 0).map(|()| at),
            KeyCode::Char('o') => self.edited.insert(at + 1, 0).map(|()| at + 1),
            KeyCode::Char('x') => self.remove(at),
            KeyCode::Char(c) if c.is_ascii_hexdigit() => {
                let digit = c.to_digit(16).unwrap_or(0) as u8;
                let byte = self.edited.bytes.get(at).copied().unwrap_or(0);
                let (byte, next) = match second {
                    false => (digit << 4 | byte & 0x0F, at),
                    true => (byte & 0xF0 | digit, at + 1),
                };
                let set = self.edited.set_byte(at, byte);
                self.second = !second && set.is_ok();
                set.map(|()| next)
            }
            KeyCode::Backspace => return Action::Move,
            _ => return Action::Move,
        };
        match result {
            Ok(at) => Action::Changed(at),
            Err(e) => {
                self.error = Some(e.to_string());
                Action::None
            }
        }
    }

    fn remove(&mut self, at: usize) -> Result<usize, EditError> {
        self.edited.remove(at).map(|()| at)
    }

    pub fn hint(&self) -> String {
        let typing = match (self.text, self.second) {
            (true, _) => "type text  Ins Del: insert, remove  Tab: hex",
            (false, true) => "type the second digit",
            (false, false) => "0-9 a-f: replace  i o x: insert, append, remove  Tab: text",
        };
        format!("{typing}  Enter: apply  Esc: cancel")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use afpeek_core::{CodePage, Edits, Index};

    /// A NOP holding "AB".
    fn draft() -> Draft {
        let data = [0x5A, 0, 10, 0xD3, 0xEE, 0xEE, 0, 0, 0, 0xC1, 0xC2];
        let index = Index::build(&data);
        Draft::new(0, Edits::default().record(&data, &index, 0).unwrap())
    }

    #[test]
    fn digits_then_text() {
        let column = TextColumn::Ebcdic(CodePage::Cp500);
        let mut d = draft();
        assert_eq!(d.key(KeyCode::Char('c'), 9, column), Action::Changed(9));
        assert!(d.hint().starts_with("type the second"));
        assert_eq!(d.key(KeyCode::Char('3'), 9, column), Action::Changed(10));
        // A move in between: a first digit again.
        d.key(KeyCode::Char('d'), 10, column);
        assert_eq!(d.key(KeyCode::Left, 10, column), Action::Move);
        d.key(KeyCode::Char('e'), 10, column);
        assert_eq!(d.edited.bytes[9..], [0xC3, 0xE2]);
        d.key(KeyCode::Tab, 10, column);
        assert_eq!(d.key(KeyCode::Char('x'), 10, column), Action::Changed(11));
        assert_eq!(d.edited.bytes[9..], [0xC3, 0xA7]);
        assert_eq!(d.key(KeyCode::Char('€'), 10, column), Action::None);
        assert!(d.error.as_deref().unwrap().contains("no code"));
        d.key(KeyCode::Tab, 10, column);
        assert_eq!(d.key(KeyCode::Char('o'), 10, column), Action::Changed(11));
        assert_eq!(d.key(KeyCode::Char('x'), 9, column), Action::Changed(9));
        assert_eq!(d.edited.bytes[9..], [0xA7, 0]);
        // The length is not typed.
        assert_eq!(d.key(KeyCode::Char('0'), 1, column), Action::None);
        assert!(d.error.is_some());
        assert_eq!(d.edited.record.length, 10);
    }
}
