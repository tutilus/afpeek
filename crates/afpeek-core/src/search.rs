//! Incremental search over the index, the tree or the raw bytes.
//!
//! A [`Searcher`] advances by budget like indexing, and can run while the index
//! is still being built: it only looks at what is indexed so far.

use std::{fmt, ops::Range};

use memchr::memmem;

use crate::ebcdic::{self, CodePage};
use crate::index::Index;
use crate::introducer::{SfId, SfLayout};
use crate::registry;
use crate::summary::Counts;
use crate::text::{self, Phrase, Run, Runs, single_char};
use crate::tree::RecIdx;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Records with this ID.
    SfType(SfId),
    /// Begin fields whose token name contains this text, case ignored.
    Name(String),
    /// Begin Page of the n-th page, from 1.
    Page(u32),
    Bytes(Vec<u8>),
    Text {
        text: String,
        encoding: TextEncoding,
        /// Letters match in either case, in both encodings.
        ignore_case: bool,
    },
    /// Text as PTX records show it, whatever control sequences cut it: in EBCDIC
    /// (`cp`), ASCII or UTF-16BE. A space also matches a move or a new line.
    Shown {
        text: String,
        cp: CodePage,
        ignore_case: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Ebcdic(CodePage),
    Ascii,
    /// Big endian, as TrueType and OpenType fonts take.
    Utf16,
    /// Both at once.
    Any(CodePage),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryError {
    Empty,
    UnknownSf(String),
    BadHex(String),
    BadPage(String),
    /// Character with no code in the requested encoding.
    Unencodable(char),
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QueryError::Empty => write!(f, "empty search"),
            QueryError::UnknownSf(s) => write!(f, "unknown structured field {s}"),
            QueryError::BadHex(s) => write!(f, "invalid hex {s}"),
            QueryError::BadPage(s) => write!(f, "invalid page {s}"),
            QueryError::Unencodable(c) => write!(f, "{c:?} cannot be encoded"),
        }
    }
}

impl std::error::Error for QueryError {}

/// How text matches letter case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Case {
    /// Ignored unless the text holds an uppercase letter, as vim's `smartcase`.
    #[default]
    Smart,
    Sensitive,
    Insensitive,
}

impl Case {
    pub const ALL: [Case; 3] = [Case::Smart, Case::Sensitive, Case::Insensitive];

    pub fn name(self) -> &'static str {
        match self {
            Case::Smart => "smart",
            Case::Sensitive => "sensitive",
            Case::Insensitive => "insensitive",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|c| c.name().eq_ignore_ascii_case(name))
    }

    fn ignores(self, text: &str) -> bool {
        match self {
            Case::Smart => !text.chars().any(char::is_uppercase),
            Case::Sensitive => false,
            Case::Insensitive => true,
        }
    }
}

/// Settings a frontend passes to [`Query::parse`], from its configuration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    /// EBCDIC code page for text.
    pub cp: CodePage,
    pub case: Case,
}

/// Syntax help for [`Query::parse`].
pub const QUERY_SYNTAX: &str = "text  ptx:shown text  sf:BPG  name:INV  page:3  x:5A0010  e:/a:text (EBCDIC, ASCII)  \\c any case  \\C exact case";

impl Query {
    /// Parses `prefix:value`, or bare text searched in EBCDIC and ASCII:
    /// `sf:BPG` or `sf:D3A8AF`, `name:`, `page:`, `x:` (hex, spaces allowed), `e:`, `a:`,
    /// `ptx:` (text shown by PTX records).
    /// In text, `\c` ignores case and `\C` matches it whatever `options.case`, as in vim.
    pub fn parse(input: &str, options: &SearchOptions) -> Result<Query, QueryError> {
        let cp = options.cp;
        let (prefix, value) = match input.split_once(':') {
            Some((p, v)) if ["sf", "name", "page", "x", "e", "a", "ptx"].contains(&p) => (p, v),
            _ => ("", input),
        };
        let is_text = matches!(prefix, "" | "e" | "a" | "ptx");
        let (value, case) = if is_text {
            case_override(value, options.case)
        } else {
            (value.to_owned(), options.case)
        };
        if value.is_empty() {
            return Err(QueryError::Empty);
        }
        let text = |encoding| Query::Text {
            text: value.clone(),
            encoding,
            ignore_case: case.ignores(&value),
        };
        let query = match prefix {
            "sf" => Query::SfType(parse_sf(&value)?),
            "name" => Query::Name(value.clone()),
            "page" => Query::Page(
                value
                    .trim()
                    .parse()
                    .map_err(|_| QueryError::BadPage(value.clone()))?,
            ),
            "x" => Query::Bytes(parse_hex(&value)?),
            "e" => text(TextEncoding::Ebcdic(cp)),
            "a" => text(TextEncoding::Ascii),
            "ptx" if value.trim().is_empty() => return Err(QueryError::Empty),
            "ptx" => Query::Shown {
                text: value.clone(),
                cp,
                ignore_case: case.ignores(&value),
            },
            _ => text(TextEncoding::Any(cp)),
        };
        // Check the encoding now, so the searcher cannot fail.
        query.patterns()?;
        Ok(query)
    }

    /// Patterns scanned for, empty when the index or tree is walked instead.
    fn patterns(&self) -> Result<Vec<Pattern>, QueryError> {
        let Query::Text {
            text,
            encoding,
            ignore_case,
        } = self
        else {
            return Ok(match self {
                Query::Bytes(b) => vec![Pattern::exact(b, None)],
                _ => Vec::new(),
            });
        };
        let ignore_case = *ignore_case;
        // Each character as the bytes it may take: both cases if ignored.
        let ascii = |text: &str| {
            text.chars()
                .map(|c| match u8::try_from(c) {
                    Ok(b) if b.is_ascii() && ignore_case => {
                        Ok([b.to_ascii_lowercase(), b.to_ascii_uppercase()])
                    }
                    Ok(b) if b.is_ascii() => Ok([b, b]),
                    _ => Err(QueryError::Unencodable(c)),
                })
                .collect::<Result<Vec<_>, _>>()
                .map(|bytes| Pattern::new(bytes, Some(TextEncoding::Ascii)))
        };
        let utf16 = |text: &str| {
            let units = |c: String| {
                c.encode_utf16()
                    .flat_map(u16::to_be_bytes)
                    .collect::<Vec<_>>()
            };
            let bytes = text.chars().flat_map(|c| {
                let [c, lower, upper] = [
                    c.to_string(),
                    c.to_lowercase().to_string(),
                    c.to_uppercase().to_string(),
                ]
                .map(units);
                // Cases of other lengths keep `c`.
                let case = |b: Vec<u8>| {
                    if ignore_case && b.len() == c.len() {
                        b
                    } else {
                        c.clone()
                    }
                };
                case(lower)
                    .into_iter()
                    .zip(case(upper))
                    .map(|(a, b)| [a, b])
                    .collect::<Vec<_>>()
            });
            Pattern::new(bytes.collect(), Some(TextEncoding::Utf16))
        };
        let ebcdic = |text: &str, cp: CodePage| {
            text.chars()
                .map(|c| {
                    let b = cp.encode(c).ok_or(QueryError::Unencodable(c))?;
                    if !ignore_case {
                        return Ok([b, b]);
                    }
                    // A case with no single-character equivalent in `cp` keeps `c` (ß).
                    let case = |cases: String| match cases.chars().collect::<Vec<_>>()[..] {
                        [x] => cp.encode(x).unwrap_or(b),
                        _ => b,
                    };
                    Ok([
                        case(c.to_lowercase().collect()),
                        case(c.to_uppercase().collect()),
                    ])
                })
                .collect::<Result<Vec<_>, _>>()
                .map(|bytes| Pattern::new(bytes, Some(TextEncoding::Ebcdic(cp))))
        };
        Ok(match *encoding {
            TextEncoding::Ebcdic(cp) => vec![ebcdic(text, cp)?],
            TextEncoding::Ascii => vec![ascii(text)?],
            TextEncoding::Utf16 => vec![utf16(text)],
            // Search in whichever encodings can express the text.
            TextEncoding::Any(cp) => {
                let found: Vec<_> = [ebcdic(text, cp), ascii(text)]
                    .into_iter()
                    .filter_map(Result::ok)
                    .collect();
                match found.as_slice() {
                    [] => return Err(ebcdic(text, cp).err().unwrap()),
                    // Same bytes either way: one pass, shown as EBCDIC.
                    [one, two] if one.bytes == two.bytes => found.into_iter().take(1).collect(),
                    _ => found,
                }
            }
        })
    }
}

/// Bytes to find: each position accepts one of two bytes (letter cases).
struct Pattern {
    bytes: Vec<[u8; 2]>,
    /// Set when every position has a single byte.
    finder: Option<memmem::Finder<'static>>,
    encoding: Option<TextEncoding>,
}

impl Pattern {
    fn new(bytes: Vec<[u8; 2]>, encoding: Option<TextEncoding>) -> Self {
        let finder = bytes.iter().all(|[a, b]| a == b).then(|| {
            let needle: Vec<u8> = bytes.iter().map(|[a, _]| *a).collect();
            memmem::Finder::new(&needle).into_owned()
        });
        Self {
            bytes,
            finder,
            encoding,
        }
    }

    fn exact(bytes: &[u8], encoding: Option<TextEncoding>) -> Self {
        Self::new(bytes.iter().map(|&b| [b, b]).collect(), encoding)
    }

    /// Match starts in `window`, increasing.
    fn find_iter<'w>(&'w self, window: &'w [u8]) -> Box<dyn Iterator<Item = usize> + 'w> {
        if let Some(finder) = &self.finder {
            return Box::new(finder.find_iter(window));
        }
        // Candidates on the first byte, then the rest checked in place.
        let [a, b] = self.bytes[0];
        let len = self.bytes.len();
        Box::new(memchr::memchr2_iter(a, b, window).filter(move |&pos| {
            window.get(pos..pos + len).is_some_and(|w| {
                w.iter()
                    .zip(&self.bytes)
                    .all(|(&x, &[a, b])| x == a || x == b)
            })
        }))
    }
}

/// Removes `\c` and `\C` from `text`; the last one sets the case.
fn case_override(text: &str, case: Case) -> (String, Case) {
    let mut out = String::with_capacity(text.len());
    let mut case = case;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some('c')) => case = Case::Insensitive,
            ('\\', Some('C')) => case = Case::Sensitive,
            _ => {
                out.push(c);
                continue;
            }
        }
        chars.next();
    }
    (out, case)
}

fn parse_sf(value: &str) -> Result<SfId, QueryError> {
    if let Some(def) = registry::sf_by_acronym(value.trim()) {
        return Ok(def.id);
    }
    match parse_hex(value).as_deref() {
        Ok(&[a, b, c]) => Ok(SfId([a, b, c])),
        _ => Err(QueryError::UnknownSf(value.to_owned())),
    }
}

fn parse_hex(value: &str) -> Result<Vec<u8>, QueryError> {
    let digits: Vec<u8> = value.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let bad = || QueryError::BadHex(value.to_owned());
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return Err(bad());
    }
    digits
        .chunks(2)
        .map(|pair| {
            let s = std::str::from_utf8(pair).map_err(|_| bad())?;
            u8::from_str_radix(s, 16).map_err(|_| bad())
        })
        .collect()
}

/// A match: its record (`None` for bytes outside any record) and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub rec: Option<RecIdx>,
    pub range: Range<u64>,
    /// For text, the encoding it was found in: `Ebcdic`, `Ascii` or `Utf16`.
    pub encoding: Option<TextEncoding>,
}

/// A match shown in its surroundings: text in the encoding it was found in,
/// hex for bytes, the name for a name. Control characters show as `·`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub before: String,
    pub matched: String,
    pub after: String,
}

impl Hit {
    /// Up to `around` bytes on each side, within the match's record, and within
    /// its data when the match is there (not the introducer decoded as text);
    /// `cp` decodes names. `None` for queries matching whole records (`sf:`,
    /// `page:`), which have no context.
    pub fn context(
        &self,
        data: &[u8],
        index: &Index,
        query: &Query,
        cp: CodePage,
        around: usize,
    ) -> Option<Context> {
        let (start, end) = (self.range.start, self.range.end);
        let bounds = match self.rec.and_then(|r| index.records.get(r as usize)) {
            Some(rec) => {
                let fields = if rec.is_line_data() {
                    rec.offset + u64::from(rec.prefix)..rec.end()
                } else {
                    SfLayout::compute(data, rec).0.data
                };
                if fields.start <= start && end <= fields.end {
                    fields
                } else {
                    rec.offset..rec.end()
                }
            }
            None => 0..data.len() as u64,
        };
        let bytes = |range: Range<u64>| {
            let start = range.start.clamp(bounds.start, bounds.end) as usize;
            let end = range.end.clamp(bounds.start, bounds.end) as usize;
            data.get(start..end).unwrap_or_default()
        };
        let around = around as u64;
        let matched = bytes(start..end);
        let show = |b: &[u8]| match self.encoding {
            Some(TextEncoding::Utf16) => {
                let chars = text::chars(b, true, char::from);
                chars.map(|(c, _)| text::printable(c)).collect()
            }
            Some(TextEncoding::Ascii) => printable(&String::from_utf8_lossy(b)),
            Some(TextEncoding::Ebcdic(cp) | TextEncoding::Any(cp)) => {
                printable(&ebcdic::decode(b, cp))
            }
            None => b
                .iter()
                .map(|x| format!("{x:02X}"))
                .collect::<Vec<_>>()
                .join(" "),
        };
        match query {
            Query::SfType(_) | Query::Page(_) => None,
            // The text around, not the control sequences.
            Query::Shown { cp, .. } => {
                let ascii = self.encoding == Some(TextEncoding::Ascii);
                let mut glyphs = Vec::new();
                let single = |b| single_char(b, (!ascii).then_some(*cp));
                text::glyphs(data, bounds, single, usize::MAX, &mut glyphs);
                let first = glyphs.partition_point(|g| g.start < start);
                let last = glyphs.partition_point(|g| g.start < end);
                let from = first.saturating_sub(around as usize);
                let to = (last + around as usize).min(glyphs.len());
                // Drawn in one go, so that gaps at the match's ends show.
                let upto = |end: usize| text::line(&glyphs[from..end], text::ON_ONE_LINE);
                let (before, matched, after) = (upto(first), upto(last), upto(to));
                Some(Context {
                    matched: matched[before.len()..].to_owned(),
                    after: after[matched.len()..].to_owned(),
                    before,
                })
            }
            Query::Name(_) => Some(Context {
                before: String::new(),
                matched: printable(ebcdic::decode(matched, cp).trim_end()),
                after: String::new(),
            }),
            Query::Bytes(_) | Query::Text { .. } => {
                let mut before = show(bytes(start.saturating_sub(around)..start));
                let mut after = show(bytes(end..end.saturating_add(around)));
                // Hex bytes stay apart from the match.
                if self.encoding.is_none() {
                    if !before.is_empty() {
                        before.push(' ');
                    }
                    if !after.is_empty() {
                        after.insert(0, ' ');
                    }
                }
                Some(Context {
                    before,
                    matched: show(matched),
                    after,
                })
            }
        }
    }
}

fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '·' } else { c })
        .collect()
}

/// Matches by type of the record holding them, kept up to date as they come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchCounts {
    pub by_type: Counts<SfId>,
    /// Matches in bytes outside any record.
    pub outside: u64,
    /// Hits counted so far.
    counted: usize,
}

impl MatchCounts {
    /// Counts the hits added since the last call: `hits` only grows (or is
    /// truncated before this is called).
    pub fn update(&mut self, index: &Index, hits: &[Hit]) {
        for hit in hits.get(self.counted..).unwrap_or_default() {
            match hit.rec.and_then(|r| index.records.get(r as usize)) {
                Some(rec) => self.by_type.add(rec.id, 1),
                None => self.outside += 1,
            }
        }
        self.counted = self.counted.max(hits.len());
    }

    /// Types from the most matches to the fewest, ties in ID order.
    pub fn most_first(&self) -> Vec<(SfId, u64)> {
        let mut types: Vec<_> = self.by_type.iter().collect();
        types.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        types
    }
}

/// Budget taken by a byte of text read as shown, scanning one being 1.
const SHOWN_COST: u64 = 16;

/// Search in progress. Hits come in file order.
pub struct Searcher<'a> {
    data: &'a [u8],
    query: Query,
    patterns: Vec<Pattern>,
    /// For [`Query::Shown`].
    phrase: Option<Phrase>,
    /// Text of the PTX being searched, kept to allocate once.
    runs: Vec<Run>,
    /// Next byte to scan, record or node to look at.
    next: u64,
    cp: CodePage,
}

impl<'a> Searcher<'a> {
    /// `cp` decodes names for [`Query::Name`].
    pub fn new(data: &'a [u8], query: Query, cp: CodePage) -> Result<Self, QueryError> {
        let patterns = query.patterns()?;
        let phrase = match &query {
            Query::Shown {
                text,
                cp,
                ignore_case,
            } => Some(Phrase::new(text, *ignore_case, *cp).ok_or(QueryError::Empty)?),
            _ => None,
        };
        Ok(Self {
            data,
            query,
            patterns,
            phrase,
            runs: Vec::new(),
            next: 0,
            cp,
        })
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    /// Searches at least `budget` bytes (a record or node counts for 16) of what
    /// `index` covers, `indexed` being the bytes indexed so far, appending to `hits`.
    /// Returns how far the search got, in file bytes.
    pub fn advance(
        &mut self,
        index: &Index,
        indexed: u64,
        budget: usize,
        hits: &mut Vec<Hit>,
    ) -> crate::Progress {
        let total = self.data.len() as u64;
        let budget_items = (budget / 16).max(1) as u64;
        let done = match &self.query {
            Query::SfType(id) => self.walk_records(index, *id, budget_items, hits),
            Query::Name(name) => {
                let name = name.to_lowercase();
                self.walk_names(index, &name, budget_items, hits)
            }
            Query::Page(n) => self.page(index, *n, hits),
            Query::Shown { .. } => self.walk_shown(index, budget, hits),
            Query::Bytes(_) | Query::Text { .. } => self.scan(index, indexed, budget, hits),
        };
        let complete = indexed >= total && done;
        crate::Progress {
            done: if complete {
                total
            } else {
                self.position(index).min(indexed)
            },
            total,
        }
    }

    /// File offset reached, for progress.
    fn position(&self, index: &Index) -> u64 {
        let rec_offset = |i: usize| index.records.get(i).map_or(u64::MAX, |r| r.offset);
        match self.query {
            Query::SfType(_) | Query::Page(_) | Query::Shown { .. } => {
                rec_offset(self.next as usize)
            }
            Query::Name(_) => index
                .tree
                .nodes()
                .get(self.next as usize)
                .map_or(u64::MAX, |n| rec_offset(n.begin as usize)),
            _ => self.next,
        }
    }

    /// Returns whether every indexed record was looked at.
    fn walk_records(&mut self, index: &Index, id: SfId, budget: u64, hits: &mut Vec<Hit>) -> bool {
        let end = (self.next + budget).min(index.records.len() as u64);
        for i in self.next..end {
            let rec = &index.records[i as usize];
            if rec.id == id {
                hits.push(Hit {
                    rec: Some(i as RecIdx),
                    range: rec.offset..rec.end(),
                    encoding: None,
                });
            }
        }
        self.next = end;
        end == index.records.len() as u64
    }

    /// Reads the text of the next PTX records, each on its own.
    fn walk_shown(&mut self, index: &Index, budget: usize, hits: &mut Vec<Hit>) -> bool {
        let Some(phrase) = &self.phrase else {
            return true;
        };
        let mut left = budget as u64;
        let mut found = Vec::new();
        while let Some(rec) = index.records.get(self.next as usize) {
            if left == 0 {
                return false;
            }
            let i = self.next as RecIdx;
            self.next += 1;
            let is_text = registry::sf_syntax(rec.id)
                .is_some_and(|s| s.content == Some(registry::syntax::Content::Ptoca));
            if !is_text {
                left = left.saturating_sub(16);
                continue;
            }
            left = left.saturating_sub(16 + SHOWN_COST * rec.span());
            let data = SfLayout::compute(self.data, rec).0.data;
            self.runs.clear();
            self.runs.extend(Runs::new(self.data, data));
            found.clear();
            phrase.find(self.data, &self.runs, &mut found);
            hits.extend(found.drain(..).map(|m| Hit {
                rec: Some(i),
                range: m.range,
                encoding: Some(match m.cp {
                    _ if m.wide => TextEncoding::Utf16,
                    Some(cp) => TextEncoding::Ebcdic(cp),
                    None => TextEncoding::Ascii,
                }),
            }));
        }
        true
    }

    fn walk_names(&mut self, index: &Index, name: &str, budget: u64, hits: &mut Vec<Hit>) -> bool {
        let nodes = index.tree.nodes();
        let end = (self.next + budget).min(nodes.len() as u64);
        for node in &nodes[self.next as usize..end as usize] {
            let Some(raw) = node.name else { continue };
            if !ebcdic::decode(&raw, self.cp).to_lowercase().contains(name) {
                continue;
            }
            // The name is the first 8 data bytes of a Begin (MO:DCA p. 34).
            let rec = &index.records[node.begin as usize];
            let start = SfLayout::compute(self.data, rec).0.data.start;
            hits.push(Hit {
                rec: Some(node.begin),
                range: start..start + 8,
                encoding: None,
            });
        }
        self.next = end;
        end == nodes.len() as u64
    }

    fn page(&mut self, index: &Index, n: u32, hits: &mut Vec<Hit>) -> bool {
        let pages = index.tree.pages();
        let page = (n as usize).checked_sub(1).and_then(|i| pages.get(i));
        if self.next == 0
            && let Some(&page) = page
        {
            let begin = index.tree.node(page).begin;
            let rec = &index.records[begin as usize];
            hits.push(Hit {
                rec: Some(begin),
                range: rec.offset..rec.end(),
                encoding: None,
            });
            self.next = 1;
        }
        // Retried until found; once the index is complete, absence is final.
        true
    }

    /// Scans `budget` bytes of the indexed part. A match may run past it.
    fn scan(&mut self, index: &Index, indexed: u64, budget: usize, hits: &mut Vec<Hit>) -> bool {
        let limit = indexed.min(self.data.len() as u64);
        let start = self.next.min(limit);
        let stop = start.saturating_add(budget as u64).min(limit);
        let longest = self
            .patterns
            .iter()
            .map(|p| p.bytes.len())
            .max()
            .unwrap_or(1);
        // Read past `stop` so that a match starting before it is complete.
        let window_end = (stop + longest as u64 - 1).min(self.data.len() as u64);
        let window = &self.data[start as usize..window_end as usize];
        let first = hits.len();
        for pattern in &self.patterns {
            let len = pattern.bytes.len() as u64;
            for pos in pattern.find_iter(window) {
                let offset = start + pos as u64;
                if offset >= stop {
                    break;
                }
                hits.push(Hit {
                    rec: index.at_offset(offset),
                    range: offset..offset + len,
                    encoding: pattern.encoding,
                });
            }
        }
        // Several patterns: keep file order.
        if self.patterns.len() > 1 {
            hits[first..].sort_by_key(|h| h.range.start);
        }
        self.next = stop;
        stop >= limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::IndexBuilder;
    use crate::testutil::{BDT, BPG, EDT, EPG, NOP, SfBuilder, ebcdic};

    fn file() -> Vec<u8> {
        let mut file = SfBuilder::new(BDT).data(&ebcdic("DOC1")).build();
        for name in ["PAGE1", "PAGE2"] {
            file.extend(SfBuilder::new(BPG).data(&ebcdic(name)).build());
            file.extend(SfBuilder::new(NOP).data(b"ascii text").build());
            file.extend(SfBuilder::new(EPG).build());
        }
        file.extend(SfBuilder::new(EDT).build());
        file
    }

    fn search(file: &[u8], input: &str) -> Vec<Hit> {
        let index = Index::build(file);
        let query = Query::parse(input, &SearchOptions::default()).unwrap();
        let mut searcher = Searcher::new(file, query, CodePage::Cp500).unwrap();
        let mut hits = Vec::new();
        let progress = searcher.advance(&index, file.len() as u64, usize::MAX, &mut hits);
        assert!(progress.is_complete());
        hits
    }

    fn recs(hits: &[Hit]) -> Vec<Option<RecIdx>> {
        hits.iter().map(|h| h.rec).collect()
    }

    #[test]
    fn context_shows_matches_in_their_surroundings() {
        let file = file();
        let index = Index::build(&file);
        let context = |input: &str, around| {
            let query = Query::parse(input, &SearchOptions::default()).unwrap();
            let hits = search(&file, input);
            hits[0].context(&file, &index, &query, CodePage::Cp500, around)
        };
        let c = context("a:text", 6).unwrap();
        // The NOP ends right after its text: nothing past the record.
        assert_eq!(
            (c.before.as_str(), c.matched.as_str(), c.after.as_str()),
            ("ascii ", "text", "")
        );
        // In the data: the introducer before the name is left out.
        let c = context("e:PAGE", 2).unwrap();
        assert_eq!(
            (c.before.as_str(), c.matched.as_str(), c.after.as_str()),
            ("", "PAGE", "1 ")
        );
        // After the low byte of the BPG's length, before its flags.
        let c = context("x:D3A8AF", 1).unwrap();
        assert_eq!(
            (c.before.as_str(), c.matched.as_str(), c.after.as_str()),
            ("10 ", "D3 A8 AF", " 00")
        );
        let c = context("name:age2", 4).unwrap();
        assert_eq!((c.before.as_str(), c.matched.as_str()), ("", "PAGE2"));
        assert_eq!(context("sf:BPG", 4), None);
        assert_eq!(context("page:2", 4), None);
    }

    #[test]
    fn finds_text_as_shown() {
        use crate::text::tests::{AMB, AMI, cs, trn, trn_wide};
        let ascii = cs(0xDA, b"Amount");
        let mut wide = Vec::new();
        for c in ["A", "m", "o", "u", "n", "t"] {
            wide.extend(trn_wide(c));
            wide.extend(cs(AMI, &[0, 9]));
        }
        let split = [trn("the Am"), cs(AMI, &[0, 9]), trn("ount")].concat();
        let words = [trn("Amount"), cs(AMB, &[0, 9]), trn("due now")].concat();
        let mut file = SfBuilder::new(NOP).data(&trn("Amount")).build();
        for data in [&ascii, &wide, &split, &words] {
            file.extend(SfBuilder::new([0xD3, 0xEE, 0x9B]).data(data).build());
        }
        let hits = search(&file, "ptx:amount");
        // Not the NOP, though it holds the same bytes as a PTX.
        assert_eq!(recs(&hits), [Some(1), Some(2), Some(3), Some(4)]);
        let cp = TextEncoding::Ebcdic(CodePage::Cp500);
        let encodings: Vec<_> = hits.iter().map(|h| h.encoding.unwrap()).collect();
        assert_eq!(
            encodings,
            [TextEncoding::Ascii, TextEncoding::Utf16, cp, cp]
        );
        // From the first letter to the last, moves included.
        assert_eq!(hits[2].range.end - hits[2].range.start, 2 + 6 + 4 + 4);
        assert!(search(&file, "e:the Amount").is_empty());

        let index = Index::build(&file);
        let context = |input: &str, i: usize, around| {
            let query = Query::parse(input, &SearchOptions::default()).unwrap();
            let c = search(&file, input)[i]
                .context(&file, &index, &query, CodePage::Cp500, around)
                .unwrap();
            [c.before, c.matched, c.after]
        };
        assert_eq!(context("ptx:amount", 0, 9), ["", "Amount", ""]);
        assert_eq!(context("ptx:amount", 1, 9), ["", "Amount", ""]);
        assert_eq!(context("ptx:amount", 2, 2), ["e ", "Am ount", ""]);
        assert_eq!(context("ptx:amount", 3, 3), ["", "Amount", " | due"]);
        assert_eq!(
            context("ptx:amount due", 0, 4),
            ["", "Amount | due", " now"]
        );

        assert!(search(&file, "ptx:amount\\C").is_empty());
        let parse = |input| Query::parse(input, &SearchOptions::default());
        assert_eq!(parse("ptx: "), Err(QueryError::Empty));

        // In small steps, the same.
        let mut searcher =
            Searcher::new(&file, parse("ptx:amount").unwrap(), CodePage::Cp500).unwrap();
        let mut stepped = Vec::new();
        while !searcher
            .advance(&index, file.len() as u64, 1, &mut stepped)
            .is_complete()
        {}
        assert_eq!(stepped, hits);
    }

    #[test]
    fn finds_utf16_bytes() {
        let query = |text: &str, ignore_case| Query::Text {
            text: text.into(),
            encoding: TextEncoding::Utf16,
            ignore_case,
        };
        let bytes: Vec<u8> = "Été €".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let file = SfBuilder::new(NOP).data(&bytes).build();
        let index = Index::build(&file);
        let find = |q: Query| {
            let mut hits = Vec::new();
            let mut searcher = Searcher::new(&file, q.clone(), CodePage::Cp500).unwrap();
            searcher.advance(&index, file.len() as u64, usize::MAX, &mut hits);
            let shown = |h: &Hit| h.context(&file, &index, &q, CodePage::Cp500, 4).unwrap();
            hits.iter()
                .map(shown)
                .map(|c| c.matched + &c.after)
                .collect::<Vec<_>>()
        };
        assert_eq!(find(query("été", true)), ["Été €"]);
        assert!(find(query("été", false)).is_empty());
    }

    #[test]
    fn match_counts_follow_the_hits() {
        let file = file();
        let index = Index::build(&file);
        let mut hits = search(&file, "e:PAGE");
        hits.extend(search(&file, "a:text"));
        hits.push(Hit {
            rec: None,
            range: 0..1,
            encoding: None,
        });
        let mut counts = MatchCounts::default();
        counts.update(&index, &hits[..1]);
        assert_eq!(counts.by_type.total(), 1);
        counts.update(&index, &hits);
        counts.update(&index, &hits);
        assert_eq!(counts.most_first(), [(SfId(BPG), 2), (SfId(NOP), 2)]);
        assert_eq!(counts.outside, 1);
        // Pages of the matches.
        let pages: Vec<_> = hits[..4]
            .iter()
            .map(|h| index.tree.page_of(h.rec.unwrap()))
            .collect();
        assert_eq!(pages, [Some(1), Some(2), Some(1), Some(2)]);
        assert_eq!(index.tree.page_of(0), None);
    }

    #[test]
    fn parses_queries() {
        let cp = CodePage::Cp500;
        let p = |s| Query::parse(s, &SearchOptions::default());
        assert_eq!(p("sf:bpg"), Ok(Query::SfType(SfId(BPG))));
        assert_eq!(p("sf:D3 A8 AF"), Ok(Query::SfType(SfId(BPG))));
        assert_eq!(p("x:5a 00"), Ok(Query::Bytes(vec![0x5A, 0])));
        assert_eq!(p("page:2"), Ok(Query::Page(2)));
        assert_eq!(p("name:pa"), Ok(Query::Name("pa".into())));
        assert_eq!(
            p("abc:d"),
            Ok(Query::Text {
                text: "abc:d".into(),
                encoding: TextEncoding::Any(cp),
                ignore_case: true,
            })
        );
        assert_eq!(p(""), Err(QueryError::Empty));
        assert_eq!(p("sf:XYZ"), Err(QueryError::UnknownSf("XYZ".into())));
        assert_eq!(p("x:5"), Err(QueryError::BadHex("5".into())));
        assert_eq!(p("page:two"), Err(QueryError::BadPage("two".into())));
        assert_eq!(p("a:é"), Err(QueryError::Unencodable('é')));
        // é exists in CP500 only: bare text still searches it there.
        assert!(p("é").is_ok());
        assert_eq!(p("e:€"), Err(QueryError::Unencodable('€')));
    }

    #[test]
    fn finds_records_by_type() {
        let file = file();
        let hits = search(&file, "sf:BPG");
        assert_eq!(recs(&hits), [Some(1), Some(4)]);
        assert_eq!(hits[0].range, 17..34);
    }

    #[test]
    fn finds_begin_names() {
        let file = file();
        let hits = search(&file, "name:page");
        assert_eq!(recs(&hits), [Some(1), Some(4)]);
        // The name bytes of the first BPG.
        assert_eq!(hits[0].range, 26..34);
        assert_eq!(recs(&search(&file, "name:2")), [Some(4)]);
    }

    #[test]
    fn finds_a_page() {
        let file = file();
        assert_eq!(recs(&search(&file, "page:2")), [Some(4)]);
        assert!(search(&file, "page:3").is_empty());
    }

    #[test]
    fn finds_text_in_both_encodings() {
        let file = file();
        // "PAGE" in EBCDIC in the BPGs, "text" in ASCII in the NOPs.
        assert_eq!(recs(&search(&file, "PAGE")), [Some(1), Some(4)]);
        assert_eq!(recs(&search(&file, "text")), [Some(2), Some(5)]);
        assert!(search(&file, "e:text").is_empty());
        assert!(search(&file, "a:PAGE").is_empty());
        let hits = search(&file, "x:C4D6C3F1");
        assert_eq!(recs(&hits), [Some(0)]);
        assert_eq!(hits[0].range, 9..13);
    }

    #[test]
    fn lowercase_ignores_case() {
        let file = file();
        // "PAGE1" in EBCDIC, "ascii text" in ASCII.
        assert_eq!(recs(&search(&file, "page")), [Some(1), Some(4)]);
        assert_eq!(recs(&search(&file, "e:page1")), [Some(1)]);
        assert!(search(&file, "Page").is_empty());
        assert_eq!(recs(&search(&file, "a:ASCII")), []);
        assert_eq!(recs(&search(&file, "a:ascii")), [Some(2), Some(5)]);
        // Accented letters too, in EBCDIC.
        let mut file = file.clone();
        let cp = CodePage::Cp500;
        let word: Vec<u8> = "ÉTÉ".chars().map(|c| cp.encode(c).unwrap()).collect();
        file.extend(SfBuilder::new(NOP).data(&word).build());
        assert_eq!(recs(&search(&file, "été")), [Some(8)]);
        assert!(search(&file, "Été").is_empty());
    }

    #[test]
    fn case_follows_options_and_overrides() {
        let file = file();
        let with = |input: &str, case| {
            let options = SearchOptions {
                case,
                ..Default::default()
            };
            let index = Index::build(&file);
            let query = Query::parse(input, &options).unwrap();
            let mut hits = Vec::new();
            Searcher::new(&file, query, CodePage::Cp500)
                .unwrap()
                .advance(&index, file.len() as u64, usize::MAX, &mut hits);
            hits.len()
        };
        // "PAGE1", "PAGE2" in EBCDIC.
        assert_eq!(with("page", Case::Smart), 2);
        assert_eq!(with("page", Case::Sensitive), 0);
        assert_eq!(with("Page", Case::Insensitive), 2);
        assert_eq!(with("Page", Case::Smart), 0);
        // In-query overrides win, wherever they are.
        assert_eq!(with("page\\C", Case::Smart), 0);
        assert_eq!(with("\\cPage", Case::Sensitive), 2);
        assert_eq!(with("e:Pa\\cge", Case::Smart), 2);
        // Not in other queries, and not left alone.
        let options = SearchOptions::default();
        assert_eq!(Query::parse("\\c", &options), Err(QueryError::Empty));
        assert_eq!(
            Query::parse("x:5A\\c", &options),
            Err(QueryError::BadHex("5A\\c".into()))
        );
        assert_eq!(Case::from_name("Sensitive"), Some(Case::Sensitive));
        assert_eq!(Case::from_name("smartcase"), None);
    }

    #[test]
    fn hits_tell_their_encoding() {
        let file = file();
        let encodings =
            |input| -> Vec<_> { search(&file, input).iter().map(|h| h.encoding).collect() };
        let cp = CodePage::Cp500;
        assert_eq!(encodings("PAGE1"), [Some(TextEncoding::Ebcdic(cp))]);
        assert_eq!(encodings("ascii"), [Some(TextEncoding::Ascii); 2]);
        assert_eq!(encodings("x:40"), [None; 10]);
        assert_eq!(encodings("sf:BPG"), [None; 2]);
    }

    #[test]
    fn bytes_outside_records_have_no_record() {
        let mut file = file();
        file.extend_from_slice(b"\x01\x02stray");
        let hits = search(&file, "a:stray");
        assert_eq!(recs(&hits), [None]);
    }

    #[test]
    fn small_budgets_and_partial_index_find_the_same_hits() {
        let file = file();
        let expected = search(&file, "x:40");
        assert!(expected.len() > 2);
        // Index and search in small steps, the search lagging behind.
        let mut builder = IndexBuilder::new(&file, crate::Envelope::Sf);
        let mut index = Index::default();
        let query = Query::parse("x:40", &SearchOptions::default()).unwrap();
        let mut searcher = Searcher::new(&file, query, CodePage::Cp500).unwrap();
        let mut hits = Vec::new();
        loop {
            let indexed = builder.advance(20, &mut index);
            let progress = searcher.advance(&index, indexed.done, 7, &mut hits);
            if progress.is_complete() {
                break;
            }
            assert!(progress.done <= indexed.done);
        }
        assert_eq!(hits, expected);
    }

    #[test]
    fn matches_across_budget_boundaries() {
        let file = file();
        let index = Index::build(&file);
        let query = Query::parse("a:ascii text", &SearchOptions::default()).unwrap();
        let mut searcher = Searcher::new(&file, query, CodePage::Cp500).unwrap();
        let mut hits = Vec::new();
        while !searcher
            .advance(&index, file.len() as u64, 3, &mut hits)
            .is_complete()
        {}
        assert_eq!(recs(&hits), [Some(2), Some(5)]);
    }
}
