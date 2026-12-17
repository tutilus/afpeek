//! Bytes of the whole file replaced, inserted and removed, whatever its structure:
//! nothing is recomputed. A piece table: the file stays in place, only the bytes
//! added are kept.

use std::{
    io::{self, Write},
    ops::Range,
};

use crate::index::Progress;

/// Consecutive bytes of the result.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    /// Of the file.
    File(Range<u64>),
    /// Of the bytes added.
    Added(Range<u64>),
}

impl Piece {
    fn range(&self) -> &Range<u64> {
        match self {
            Piece::File(r) | Piece::Added(r) => r,
        }
    }

    fn len(&self) -> u64 {
        self.range().end - self.range().start
    }

    /// The part from `from` to `to`, counted from its start.
    fn part(&self, from: u64, to: u64) -> Piece {
        let start = self.range().start;
        match self {
            Piece::File(_) => Piece::File(start + from..start + to),
            Piece::Added(_) => Piece::Added(start + from..start + to),
        }
    }
}

/// A byte of the result, and its offset in the file unless it was added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Byte {
    pub value: u8,
    pub origin: Option<u64>,
}

/// What a change put in place of what.
#[derive(Debug, Clone)]
struct Step {
    at: u64,
    removed: Vec<Piece>,
    added: u64,
}

/// Pending changes to the bytes of a file.
#[derive(Debug)]
pub struct RawEdits {
    pieces: Vec<Piece>,
    added: Vec<u8>,
    len: u64,
    steps: Vec<Step>,
}

impl RawEdits {
    /// No change yet to a file of `len` bytes.
    pub fn new(len: u64) -> Self {
        let file = Piece::File(0..len);
        Self {
            pieces: Vec::from_iter((len > 0).then_some(file)),
            added: Vec::new(),
            len,
            steps: Vec::new(),
        }
    }

    /// Length of the result.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Changes made, each undone in one go.
    pub fn changes(&self) -> usize {
        self.steps.len()
    }

    /// Puts `bytes` in place of `remove` bytes at `at`, both cut to the result.
    /// `continued` makes one change with the last one, if it added the bytes this
    /// one replaces: typing the second digit of a byte.
    pub fn splice(&mut self, at: u64, remove: u64, bytes: &[u8], continued: bool) {
        let at = at.min(self.len);
        let remove = remove.min(self.len - at);
        if remove == 0 && bytes.is_empty() {
            return;
        }
        let start = self.added.len() as u64;
        self.added.extend_from_slice(bytes);
        let added = bytes.len() as u64;
        let new = Vec::from_iter((added > 0).then_some(Piece::Added(start..start + added)));
        let removed = self.put(at, remove, new);
        let continues =
            |s: &&mut Step| continued && s.at == at && s.added == remove && remove == added;
        if self.steps.last_mut().filter(continues).is_none() {
            self.steps.push(Step { at, removed, added });
        }
    }

    /// Replaces pieces, returning those taken out.
    fn put(&mut self, at: u64, remove: u64, new: Vec<Piece>) -> Vec<Piece> {
        let first = self.cut(at);
        let end = self.cut(at + remove);
        let added: u64 = new.iter().map(Piece::len).sum();
        self.len = self.len - remove + added;
        let count = new.len();
        let removed = self.pieces.splice(first..end, new).collect();
        // Pieces that follow each other become one again, so that typing a run of
        // bytes does not leave one each.
        for i in (first.max(1)..=first + count).rev() {
            let Some([a, b]) = self.pieces.get(i - 1..=i) else {
                continue;
            };
            let joined = match (a, b) {
                (Piece::File(a), Piece::File(b)) if a.end == b.start => Piece::File(a.start..b.end),
                (Piece::Added(a), Piece::Added(b)) if a.end == b.start => {
                    Piece::Added(a.start..b.end)
                }
                _ => continue,
            };
            self.pieces.splice(i - 1..=i, [joined]);
        }
        removed
    }

    /// Makes a piece start at `at`, returning its index.
    fn cut(&mut self, at: u64) -> usize {
        let mut start = 0;
        for i in 0..self.pieces.len() {
            let len = self.pieces[i].len();
            if at == start {
                return i;
            }
            if at < start + len {
                let piece = self.pieces[i].clone();
                let halves = [piece.part(0, at - start), piece.part(at - start, len)];
                self.pieces.splice(i..=i, halves);
                return i + 1;
            }
            start += len;
        }
        self.pieces.len()
    }

    /// Undoes the last change, returning where it was.
    pub fn undo(&mut self) -> Option<u64> {
        let Step { at, removed, added } = self.steps.pop()?;
        self.put(at, added, removed);
        Some(at)
    }

    /// Bytes of the result in `range`, cut to it. `data` is the file.
    pub fn read(&self, data: &[u8], range: Range<u64>) -> Vec<Byte> {
        let mut out = Vec::new();
        let mut start = 0;
        for piece in &self.pieces {
            let end = start + piece.len();
            let (from, to) = (range.start.max(start), range.end.min(end));
            if from < to {
                let part = piece.part(from - start, to - start);
                let offsets = part.range().clone();
                out.extend(offsets.map(|o| match part {
                    Piece::File(_) => Byte {
                        value: data[o as usize],
                        origin: Some(o),
                    },
                    Piece::Added(_) => Byte {
                        value: self.added[o as usize],
                        origin: None,
                    },
                }));
            }
            if end >= range.end {
                break;
            }
            start = end;
        }
        out
    }

    /// Where byte `offset` of the file is in the result, or the first one kept
    /// after it; the end if there is none.
    pub fn position(&self, offset: u64) -> u64 {
        let mut start = 0;
        for piece in &self.pieces {
            if let Piece::File(r) = piece
                && offset < r.end
            {
                return start + offset.saturating_sub(r.start);
            }
            start += piece.len();
        }
        self.len
    }

    /// Offset in the file of byte `at` of the result, or of the first byte kept
    /// before it.
    pub fn origin(&self, at: u64) -> Option<u64> {
        let mut found = None;
        let mut start = 0;
        for piece in &self.pieces {
            if start > at {
                break;
            }
            if let Piece::File(r) = piece {
                found = Some((r.start + at - start).min(r.end - 1));
            }
            start += piece.len();
        }
        found
    }

    /// Starts writing the result.
    pub fn save(&self) -> RawSave {
        let mut pieces = self.pieces.clone();
        pieces.reverse();
        RawSave {
            pieces,
            added: self.added.clone(),
            progress: Progress {
                done: 0,
                total: self.len,
            },
        }
    }
}

/// The result being written by budget.
#[derive(Debug)]
pub struct RawSave {
    /// The next one last.
    pieces: Vec<Piece>,
    added: Vec<u8>,
    progress: Progress,
}

impl RawSave {
    pub fn progress(&self) -> Progress {
        self.progress
    }

    /// Writes about `budget` bytes more. `data` is the file.
    pub fn advance(
        &mut self,
        data: &[u8],
        budget: usize,
        out: &mut impl Write,
    ) -> io::Result<Progress> {
        let mut left = budget.max(1) as u64;
        while left > 0
            && let Some(piece) = self.pieces.pop()
        {
            let n = piece.len().min(left);
            let part = piece.part(0, n);
            let range = part.range().start as usize..part.range().end as usize;
            out.write_all(match part {
                Piece::File(_) => &data[range],
                Piece::Added(_) => &self.added[range],
            })?;
            if n < piece.len() {
                self.pieces.push(piece.part(n, piece.len()));
            }
            left -= n;
            self.progress.done += n;
        }
        Ok(self.progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(edits: &RawEdits, data: &[u8]) -> Vec<u8> {
        let all = edits.read(data, 0..u64::MAX);
        assert_eq!(all.len() as u64, edits.len());
        // Saved the same, whatever the budget.
        for budget in [1, 3, usize::MAX] {
            let mut save = edits.save();
            let mut out = Vec::new();
            while !save.advance(data, budget, &mut out).unwrap().is_complete() {}
            assert!(out.iter().eq(all.iter().map(|b| &b.value)));
        }
        all.iter().map(|b| b.value).collect()
    }

    #[test]
    fn replace_insert_remove_undo() {
        let data = b"0123456789";
        let mut e = RawEdits::new(10);
        e.splice(2, 1, b"X", false);
        assert_eq!(bytes(&e, data), b"01X3456789");
        e.splice(5, 0, b"ab", false);
        assert_eq!(bytes(&e, data), b"01X34ab56789");
        e.splice(1, 3, b"", false);
        assert_eq!(bytes(&e, data), b"04ab56789");
        e.splice(9, 0, b"end", false);
        e.splice(0, 1, b"", false);
        assert_eq!(bytes(&e, data), b"4ab56789end");
        assert_eq!(e.changes(), 5);
        let undone: Vec<_> = std::iter::from_fn(|| e.undo()).collect();
        assert_eq!(undone, [0, 9, 1, 5, 2]);
        assert_eq!(bytes(&e, data), data);
        assert_eq!(e.pieces, [Piece::File(0..10)]);
    }

    #[test]
    fn typing_makes_one_piece_and_one_change_per_byte() {
        let data = b"0123456789";
        let mut e = RawEdits::new(10);
        for at in 3..6 {
            // Two digits each.
            e.splice(at, 1, b"?", false);
            e.splice(at, 1, b"!", true);
        }
        assert_eq!(bytes(&e, data), b"012!!!6789");
        assert_eq!(e.changes(), 3);
        e.undo();
        assert_eq!(bytes(&e, data), b"012!!56789");
        let mut e = RawEdits::new(10);
        for (i, c) in b"abcdef".iter().enumerate() {
            e.splice(4 + i as u64, 0, &[*c], false);
        }
        assert_eq!(bytes(&e, data), b"0123abcdef456789");
        assert_eq!(e.pieces.len(), 3);
    }

    #[test]
    fn offsets_map_both_ways() {
        let data = b"0123456789";
        let mut e = RawEdits::new(10);
        e.splice(4, 2, b"abc", false);
        let origins: Vec<_> = e.read(data, 3..8).iter().map(|b| b.origin).collect();
        assert_eq!(origins, [Some(3), None, None, None, Some(6)]);
        assert_eq!(
            [0, 3, 4, 5, 6, 9, 99].map(|o| e.position(o)),
            [0, 3, 7, 7, 7, 10, 11]
        );
        assert_eq!(
            [0, 3, 5, 7, 10].map(|o| e.origin(o)),
            [0, 3, 3, 6, 9].map(Some)
        );
    }

    #[test]
    fn anything_goes_even_nothing() {
        let data = b"01";
        let mut e = RawEdits::new(2);
        e.splice(0, 99, b"", false);
        assert!(e.is_empty());
        assert_eq!(bytes(&e, data), b"");
        assert_eq!(e.origin(0), None);
        e.splice(50, 1, b"new", false);
        assert_eq!(bytes(&e, data), b"new");
        e.splice(1, 0, b"", false);
        assert_eq!(e.changes(), 2);
        let mut e = RawEdits::new(0);
        e.splice(0, 0, b"a", false);
        assert_eq!(bytes(&e, &[]), b"a");
    }

    /// Against the same changes on plain bytes.
    #[test]
    fn same_as_changing_a_vec() {
        let data: Vec<u8> = (0..200).collect();
        let mut e = RawEdits::new(200);
        let mut states = vec![data.clone()];
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        for _ in 0..300 {
            let mut plain = states.last().unwrap().clone();
            let at = next(plain.len() as u64 + 1) as usize;
            let remove = (next(6) as usize).min(plain.len() - at);
            let insert: Vec<u8> = (0..next(5)).map(|_| next(256) as u8).collect();
            if remove == 0 && insert.is_empty() {
                continue;
            }
            e.splice(at as u64, remove as u64, &insert, false);
            plain.splice(at..at + remove, insert);
            let read: Vec<u8> = e.read(&data, 0..u64::MAX).iter().map(|b| b.value).collect();
            assert_eq!(read, plain);
            states.push(plain);
        }
        for state in states.iter().rev().skip(1) {
            e.undo().unwrap();
            assert_eq!(&bytes(&e, &data), state);
        }
        assert_eq!(e.pieces, [Piece::File(0..200)]);
    }
}
