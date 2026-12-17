//! The text of PTX records as it reads, whatever control sequences cut it and
//! whichever encoding its font takes: for search and one-line previews.
//!
//! Lighter than [`crate::decode`]: no part is built, so whole files can be read.

use std::ops::Range;

use memchr::memmem;

use crate::ebcdic::CodePage;

/// Control Sequence Prefix and class (PTOCA p. 38).
pub(crate) const ESCAPE: [u8; 2] = [0x2B, 0xD3];

/// What separates a run of characters from the previous one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Gap {
    /// Nothing that moves: a font or color change.
    None,
    /// A move between two letters placed one by one, which hold their own spaces.
    Letter,
    /// Another move along the line, most likely between words.
    Inline,
    /// Another line.
    Line,
}

/// What holds a run, which tells how its text can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    /// Code points between control sequences.
    Free,
    /// A TRN, whose LENGTH is at this offset.
    Transparent { length_at: u64 },
    /// An RPS, which repeats it.
    Repeated,
    /// Follows a UCT, which gives its length (p. 122).
    Complex,
    /// Follows the UCT of a glyph layout chain: the glyph IDs are presented, this
    /// text only says what they mean (p. 122).
    Glyphs,
}

/// Characters between two control sequences, or in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    /// In the file.
    pub range: Range<u64>,
    pub gap: Gap,
    /// UTF-16BE, else one byte per character.
    pub wide: bool,
    pub holder: Holder,
}

/// Whether `bytes` are UTF-16BE, `previous` being what the run before was.
///
/// The encoding is the active font's (PTOCA p. 13), which takes the page's font
/// map to know. High bytes tell it as well: those of Latin, Greek or Cyrillic
/// letters are control characters in EBCDIC and ASCII, which text does not hold.
pub(crate) fn is_wide(bytes: &[u8], previous: bool) -> bool {
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return false;
    }
    let mut high = bytes.iter().step_by(2);
    if high.clone().any(|&b| b < 0x20) {
        // With any other characters, emojis included, as long as they are valid.
        let (units, _) = bytes.as_chunks::<2>();
        let units = units.iter().map(|&u| u16::from_be_bytes(u));
        return char::decode_utf16(units).all(|c| c.is_ok());
    }
    // General punctuation and currency signs (X'20xx') are only told by context.
    previous && high.all(|&b| b < 0x40)
}

/// Characters of `bytes`, with the bytes each one takes.
pub(crate) fn chars(
    bytes: &[u8],
    wide: bool,
    single: impl Fn(u8) -> char,
) -> impl Iterator<Item = (char, Range<usize>)> {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let start = pos;
        let &first = bytes.get(pos)?;
        if !wide {
            pos += 1;
            return Some((single(first), start..pos));
        }
        let unit = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        let units = [unit(pos), unit(pos + 2)];
        let c = char::decode_utf16(units.into_iter().flatten()).next();
        let c = c
            .and_then(Result::ok)
            .unwrap_or(char::REPLACEMENT_CHARACTER);
        pos = (pos + 2 * c.len_utf16()).min(bytes.len());
        Some((c, start..pos))
    })
}

/// `bytes` as text, in UTF-16BE if they look so, else in `cp`: control characters
/// as `·`, trailing spaces dropped, as [`crate::ebcdic::decode_printable`].
pub(crate) fn decode_printable(bytes: &[u8], cp: CodePage, previous: &mut bool) -> String {
    *previous = is_wide(bytes, *previous);
    let mut text: String = chars(bytes, *previous, |b| cp.char(b))
        .map(|(c, _)| printable(c))
        .collect();
    text.truncate(text.trim_end().len());
    text
}

pub(crate) fn printable(c: char) -> char {
    if c.is_control() { '·' } else { c }
}

/// Runs of characters of the PTX data at `range` of `file`.
pub(crate) struct Runs<'a> {
    file: &'a [u8],
    pos: u64,
    end: u64,
    chained: bool,
    gap: Gap,
    /// Where the last Absolute Move Baseline went, if nothing moved since.
    baseline: Option<[u8; 2]>,
    wide: bool,
    holder: Holder,
    /// In a chain holding glyph runs.
    glyph_chain: bool,
}

impl<'a> Runs<'a> {
    pub fn new(file: &'a [u8], range: Range<u64>) -> Self {
        let end = range.end.min(file.len() as u64);
        Self {
            file,
            pos: range.start.min(end),
            end,
            chained: false,
            gap: Gap::None,
            baseline: None,
            wide: false,
            holder: Holder::Free,
            glyph_chain: false,
        }
    }

    fn run(&mut self, range: Range<u64>) -> Option<Run> {
        if range.is_empty() {
            return None;
        }
        self.wide = is_wide(
            &self.file[range.start as usize..range.end as usize],
            self.wide,
        );
        Some(Run {
            range,
            gap: std::mem::replace(&mut self.gap, Gap::None),
            wide: self.wide,
            holder: std::mem::replace(&mut self.holder, Holder::Free),
        })
    }

    /// Goes past a control sequence, returning where its characters are, if any.
    /// Stops at the end of the data on a bad length, as decoding does.
    fn sequence(&mut self) -> Range<u64> {
        let length_at = if self.chained { self.pos } else { self.pos + 2 };
        let none = self.end..self.end;
        if length_at + 2 > self.end {
            self.pos = self.end;
            return none;
        }
        let length = u64::from(self.file[length_at as usize]);
        let function = self.file[length_at as usize + 1];
        let stop = length_at + length;
        if length < 2 || stop > self.end {
            self.pos = self.end;
            return none;
        }
        self.pos = stop;
        self.holder = Holder::Free;
        // An odd type is followed by a chained sequence (p. 36).
        self.chained = function & 1 == 1;
        let parameters = length_at + 2..stop;
        let value = self.file[parameters.start as usize..stop as usize]
            .first_chunk::<2>()
            .copied();
        match function & 0xFE {
            // TRN (p. 115), and RPS after its length (p. 82).
            0xDA => {
                self.holder = Holder::Transparent { length_at };
                return parameters;
            }
            0xEE => {
                self.holder = Holder::Repeated;
                return (parameters.start + 2).min(stop)..stop;
            }
            // GLC, GIR, GAR, GOR (p. 64-71), then UCT, which ends their chain.
            0x6C | 0x8A | 0x8C | 0x8E => self.glyph_chain = self.chained,
            0x6A => {
                let in_chain = std::mem::take(&mut self.glyph_chain);
                // CTLNGTH, at 6 from the prefix.
                let length = &self.file[parameters.start as usize..stop as usize];
                if length.get(2..4).is_some_and(|l| l != [0, 0]) {
                    self.holder = if in_chain {
                        Holder::Glyphs
                    } else {
                        Holder::Complex
                    };
                }
            }
            // AMI (p. 51), RMI (p. 80).
            0xC6 | 0xC8 => self.gap = self.gap.max(Gap::Inline),
            // AMB (p. 49): some producers repeat it for each word of a line.
            0xD2 if value.is_some() && value == self.baseline => {}
            0xD2 => {
                self.baseline = value;
                self.gap = Gap::Line;
            }
            // RMB (p. 78), BLN (p. 53), STO (p. 105).
            0xD4 if value == Some([0, 0]) => {}
            0xD4 | 0xD8 | 0xF6 => {
                self.baseline = None;
                self.gap = Gap::Line;
            }
            _ => {}
        }
        none
    }
}

impl Iterator for Runs<'_> {
    type Item = Run;

    fn next(&mut self) -> Option<Run> {
        while self.pos < self.end {
            let rest = &self.file[self.pos as usize..self.end as usize];
            let range = if self.chained || rest.starts_with(&ESCAPE) {
                self.sequence()
            } else {
                // Code points up to the next prefix (p. 40).
                let len = memmem::find(rest, &ESCAPE).unwrap_or(rest.len());
                let start = self.pos;
                self.pos += len as u64;
                start..self.pos
            };
            if let Some(run) = self.run(range) {
                return Some(run);
            }
        }
        None
    }
}

/// A character of the text and its bytes in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Glyph {
    pub char: char,
    pub start: u64,
    /// 1, or 2 to 4 in UTF-16BE.
    pub len: u8,
    /// Before it.
    pub gap: Gap,
}

/// Puts in `out` the first `max` characters of the PTX data at `range`, `single`
/// reading those of one byte.
pub(crate) fn glyphs(
    file: &[u8],
    range: Range<u64>,
    single: impl Fn(u8) -> char,
    max: usize,
    out: &mut Vec<Glyph>,
) {
    out.clear();
    let mut alone = false;
    for run in Runs::new(file, range) {
        let bytes = &file[run.range.start as usize..run.range.end as usize];
        let was_alone = std::mem::replace(&mut alone, bytes.len() == 1 + usize::from(run.wide));
        let mut gap = match run.gap {
            Gap::Inline if alone && was_alone => Gap::Letter,
            gap => gap,
        };
        for (char, at) in chars(bytes, run.wide, &single) {
            if out.len() >= max {
                return;
            }
            out.push(Glyph {
                char,
                start: run.range.start + at.start as u64,
                len: at.len() as u8,
                gap: std::mem::replace(&mut gap, Gap::None),
            });
        }
    }
}

/// Characters as text: lines apart by `line_break`, words moved apart by a space.
pub(crate) fn line(glyphs: &[Glyph], line_break: &str) -> String {
    let mut out = String::with_capacity(glyphs.len());
    for (i, g) in glyphs.iter().enumerate() {
        match g.gap {
            _ if i == 0 => {}
            Gap::Line => out.push_str(line_break),
            Gap::Inline if !out.ends_with(' ') && g.char != ' ' => out.push(' '),
            _ => {}
        }
        out.push(printable(g.char));
    }
    out
}

/// Between lines shown on one.
pub(crate) const ON_ONE_LINE: &str = " | ";

/// The first `max` characters of the PTX data at `range`, on one line.
pub(crate) fn preview(file: &[u8], range: Range<u64>, cp: CodePage, max: usize) -> String {
    let mut found = Vec::new();
    glyphs(file, range, |b| cp.char(b), max, &mut found);
    line(&found, ON_ONE_LINE)
}

/// `byte` in `cp`, in ASCII if none; a control character when it has no meaning.
pub(crate) fn single_char(byte: u8, cp: Option<CodePage>) -> char {
    match cp {
        Some(cp) => cp.char(byte),
        None if byte.is_ascii() => char::from(byte),
        None => '\0',
    }
}

/// Text looked for in what PTX records show: its spaces also stand for a move or
/// a new line, and its words are found when moves cut them within a line.
#[derive(Debug)]
pub(crate) struct Phrase {
    wanted: Vec<Wanted>,
    /// Encodings of one byte per character tried, with the bytes standing for the
    /// first character: the only places looked at.
    encodings: [(Option<CodePage>, [Option<u8>; 2]); 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Space,
    /// Either of two characters: letter cases.
    Char([char; 2]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Match {
    /// From the first character to the last, control sequences included.
    pub range: Range<u64>,
    /// Encoding of its characters of one byte; ASCII if `None`.
    pub cp: Option<CodePage>,
    /// All its characters are in UTF-16BE.
    pub wide: bool,
}

/// A character among runs: the run and the byte in it.
type Place = (usize, usize);

impl Phrase {
    /// `None` if `text` holds only spaces. `cp` reads EBCDIC.
    pub fn new(text: &str, ignore_case: bool, cp: CodePage) -> Option<Self> {
        let mut wanted = Vec::new();
        for c in text.trim().chars() {
            if c.is_whitespace() {
                if wanted.last() != Some(&Wanted::Space) {
                    wanted.push(Wanted::Space);
                }
                continue;
            }
            // A case taking several characters keeps `c` (ß).
            let only = |mut cases: Vec<char>| match cases.len() {
                1 if ignore_case => cases.remove(0),
                _ => c,
            };
            wanted.push(Wanted::Char([
                only(c.to_lowercase().collect()),
                only(c.to_uppercase().collect()),
            ]));
        }
        let &Wanted::Char(first) = wanted.first()? else {
            return None;
        };
        let ascii = |c: char| u8::try_from(c).ok().filter(u8::is_ascii);
        Some(Self {
            wanted,
            encodings: [
                (Some(cp), first.map(|c| cp.encode(c))),
                (None, first.map(ascii)),
            ],
        })
    }

    /// Adds to `found` the matches in `runs` of `file`, in file order and without
    /// overlaps within an encoding.
    pub fn find(&self, file: &[u8], runs: &[Run], found: &mut Vec<Match>) {
        let before = found.len();
        for (cp, first) in self.encodings {
            // The encodings only differ for characters of one byte.
            if cp.is_none() && runs.iter().all(|r| r.wide) {
                break;
            }
            let reader = Reader { file, runs, cp };
            let mut next: Place = (0, 0);
            for (r, run) in runs.iter().enumerate() {
                let bytes = reader.bytes(run);
                while next < (r + 1, 0) {
                    let from = if next.0 == r { next.1 } else { 0 };
                    let Some(rest) = bytes.get(from..) else { break };
                    let candidate = match first {
                        _ if run.wide => (!rest.is_empty()).then_some(0),
                        [Some(a), Some(b)] => memchr::memchr2(a, b, rest),
                        [Some(a), None] | [None, Some(a)] => memchr::memchr(a, rest),
                        [None, None] => None,
                    };
                    let Some(at) = candidate.map(|at| from + at) else {
                        break;
                    };
                    let Some((end, last, wide)) = self.match_at(&reader, (r, at)) else {
                        let step = reader.char((r, at)).map_or(1, |(_, len)| len);
                        next = (r, at + step);
                        continue;
                    };
                    next = end;
                    // Already found with the first encoding.
                    if !(wide && cp.is_none()) {
                        found.push(Match {
                            range: run.range.start + at as u64..last,
                            cp,
                            wide,
                        });
                    }
                }
            }
        }
        found[before..].sort_by_key(|m| m.range.start);
    }

    /// If the phrase starts at `start`: the place after it, its end in the file,
    /// and whether it is all in UTF-16BE.
    fn match_at(&self, reader: &Reader, start: Place) -> Option<(Place, u64, bool)> {
        let mut place = start;
        let mut after_space = true;
        let mut last = 0;
        let mut wide = true;
        for wanted in &self.wanted {
            place = reader.place(place);
            match wanted {
                Wanted::Space => {
                    let mut moved = reader.gap(place)? != Gap::None;
                    while let Some((c, len)) = reader.char(place)
                        && c.is_whitespace()
                    {
                        place = reader.place((place.0, place.1 + len));
                        moved = true;
                    }
                    if !moved {
                        return None;
                    }
                    after_space = true;
                }
                Wanted::Char(cases) => {
                    let (c, len) = reader.char(place)?;
                    if !cases.contains(&c) || (!after_space && reader.gap(place)? == Gap::Line) {
                        return None;
                    }
                    let run = &reader.runs[place.0];
                    place.1 += len;
                    last = run.range.start + place.1 as u64;
                    wide &= run.wide;
                    after_space = false;
                }
            }
        }
        Some((place, last, wide))
    }
}

/// Characters of runs, read one at a time.
struct Reader<'a> {
    file: &'a [u8],
    runs: &'a [Run],
    cp: Option<CodePage>,
}

impl Reader<'_> {
    fn bytes(&self, run: &Run) -> &[u8] {
        &self.file[run.range.start as usize..run.range.end as usize]
    }

    /// `place`, or the start of the next run at the end of one.
    fn place(&self, place: Place) -> Place {
        match self.runs.get(place.0) {
            Some(run) if place.1 as u64 >= run.range.end - run.range.start => (place.0 + 1, 0),
            _ => place,
        }
    }

    /// What is before the character at `place`; `None` after the last one.
    fn gap(&self, place: Place) -> Option<Gap> {
        let run = self.runs.get(place.0)?;
        Some(if place.1 == 0 { run.gap } else { Gap::None })
    }

    /// The character at `place` and how many bytes it takes.
    fn char(&self, place: Place) -> Option<(char, usize)> {
        let run = self.runs.get(place.0)?;
        let rest = self.bytes(run).get(place.1..)?;
        let (c, at) = chars(rest, run.wide, |b| single_char(b, self.cp)).next()?;
        Some((c, at.len()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Index, Role, SfLayout, Value, decode_in};

    const CP: CodePage = CodePage::Cp500;

    /// An unchained control sequence.
    pub fn cs(function: u8, parameters: &[u8]) -> Vec<u8> {
        let mut out = vec![0x2B, 0xD3, parameters.len() as u8 + 2, function];
        out.extend_from_slice(parameters);
        out
    }

    pub fn trn(text: &str) -> Vec<u8> {
        let bytes: Vec<u8> = text.chars().map(|c| CP.encode(c).unwrap()).collect();
        cs(0xDA, &bytes)
    }

    pub fn trn_wide(text: &str) -> Vec<u8> {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        cs(0xDA, &bytes)
    }

    pub const AMI: u8 = 0xC6;
    pub const AMB: u8 = 0xD2;

    fn shown(data: &[u8]) -> String {
        preview(data, 0..data.len() as u64, CP, 1000)
    }

    #[test]
    fn moves_separate_words_and_lines() {
        let data = [
            cs(AMB, &[0, 1]),
            trn("Total"),
            cs(AMI, &[0, 9]),
            trn("amount"),
            // The same baseline again: still the same line.
            cs(AMB, &[0, 1]),
            cs(AMI, &[0, 20]),
            trn("12,50"),
            cs(AMB, &[0, 2]),
            trn("Due"),
        ]
        .concat();
        assert_eq!(shown(&data), "Total amount 12,50 | Due");
        assert_eq!(preview(&data, 0..data.len() as u64, CP, 7), "Total am");
    }

    #[test]
    fn phrases_span_moves() {
        let data = [
            cs(AMB, &[0, 1]),
            trn("Tot"),
            cs(0xC8, &[0xFF, 0xFF]),
            trn("al  due"),
            cs(AMI, &[0, 9]),
            trn("now"),
            cs(AMB, &[0, 2]),
            trn("or"),
            // A font change moves nothing.
            cs(0xF0, &[1]),
            trn("never"),
        ]
        .concat();
        let runs: Vec<_> = Runs::new(&data, 0..data.len() as u64).collect();
        let find = |text: &str, ignore_case| -> Vec<String> {
            let mut found = Vec::new();
            let phrase = Phrase::new(text, ignore_case, CP).unwrap();
            phrase.find(&data, &runs, &mut found);
            let texts = found.into_iter().filter(|m| m.cp.is_some());
            texts.map(|m| preview(&data, m.range, CP, 100)).collect()
        };
        assert_eq!(find("total due now", true), ["Tot al  due now"]);
        assert!(find("total", false).is_empty());
        assert_eq!(find("now or", true), ["now | or"]);
        // Not across lines inside a word, nor without a gap for a space.
        assert!(find("nowor", true).is_empty());
        assert_eq!(find("ornever", true), ["ornever"]);
        assert!(find("or never", true).is_empty());
        assert_eq!(find("e", true).len(), 3);
        assert!(Phrase::new("  ", true, CP).is_none());
    }

    #[test]
    fn letters_placed_one_by_one_read_as_words() {
        let mut data = Vec::new();
        for c in ["É", "t", "é", " ", "2"] {
            data.extend(cs(AMI, &[0, 9]));
            data.extend(trn_wide(c));
        }
        assert_eq!(shown(&data), "Été 2");
    }

    #[test]
    fn wide_text_is_told_from_single_bytes() {
        assert!(is_wide(&[0x00, 0x41, 0x20, 0xAC], false));
        // A euro sign alone: as the run before.
        assert!(is_wide(&[0x20, 0xAC], true));
        assert!(!is_wide(&[0x20, 0xAC], false));
        // ASCII "12", EBCDIC "AB", an odd length.
        assert!(!is_wide(b"12", false));
        assert!(!is_wide(&[0xC1, 0xC2], true));
        assert!(!is_wide(&[0, 0x41, 0], false));
        // Emojis and Chinese, with a Latin letter.
        let mixed: Vec<u8> = "a😀中".encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert!(is_wide(&mixed, false));
        // A surrogate pair, then one cut short.
        let bytes = [0xD8, 0x3D, 0xDE, 0x00, 0xD8, 0x3D];
        let chars: Vec<_> = chars(&bytes, true, char::from).collect();
        assert_eq!(chars, [('😀', 0..4), (char::REPLACEMENT_CHARACTER, 4..6)]);
    }

    #[test]
    fn damaged_sequences_stop_the_text() {
        let mut data = trn("ok");
        data.extend([0x2B, 0xD3, 0x40, 0xDA, 0xC1]);
        assert_eq!(shown(&data), "ok");
        for len in 0..data.len() {
            shown(&data[..len]);
        }
        assert_eq!(shown(&[0x2B, 0xD3, 0x02, 0xD9, 0x05]), "");
    }

    #[test]
    fn runs_are_those_of_the_decoder() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample.afp"
        );
        let file = std::fs::read(path).unwrap();
        let index = Index::build(&file);
        let mut seen = 0;
        for (i, rec) in index.records.iter().enumerate() {
            if rec.id != crate::SfId([0xD3, 0xEE, 0x9B]) {
                continue;
            }
            let data = SfLayout::compute(&file, rec).0.data;
            let runs: Vec<_> = Runs::new(&file, data).map(|r| r.range).collect();
            let decoded = decode_in(&file, &index.records, i, CP);
            let parts: Vec<_> = decoded
                .leaves()
                .into_iter()
                .filter(|p| matches!(p.value, Value::Text(_)) && !p.is_empty())
                .filter(|p| p.role == Role::Text || p.label == "TRNDATA")
                .map(|p| p.range.clone())
                .collect();
            assert_eq!(runs, parts);
            seen += runs.len();
        }
        assert!(seen > 100);
    }
}
