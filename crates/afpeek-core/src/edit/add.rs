//! Adding and removing: triplets and repeating groups in a record, records in the
//! file. What is added starts with its mandatory fields, to be filled in after.

use super::*;
use crate::registry::syntax::TRIPLET_HEADER;

/// Field of two bytes counting the repeating groups (CCP, Line Data p. 78).
const GROUP_COUNT: &str = "NumRGs";
/// Text put where something must be written.
const PLACEHOLDER: &str = "NEW";
/// Name given to an element added, at both ends.
const NAME: &str = "NEW00001";

/// What can be added to a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Addition {
    /// `name` is the type of an FQN (X'02'), 0 for other triplets.
    Triplet { id: u8, name: u8 },
    /// A repeating group.
    Group,
}

/// How an addition stands with the references.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Expected {
    /// Must be there, and is not.
    Missing,
    Allowed,
    /// Not among those the references list here.
    Unlisted,
}

/// Where additions go in a record.
struct Place {
    /// In the bytes of the context.
    at: u64,
    /// Repeating group to make longer.
    group: Option<(u64, usize)>,
    /// Fields left out that must come before.
    missing: Vec<u8>,
}

impl Edits {
    /// Where a triplet goes, part `n` being selected: after it, or after the triplet
    /// it is in; else at the end of its group, or of the record.
    fn triplet_place(
        flat: &[(usize, &Part)],
        n: usize,
        id: SfId,
        data: Range<u64>,
    ) -> Result<Place, EditError> {
        let syntax = registry::sf_syntax(id).ok_or(EditError::NothingToAdd)?;
        let mut held_by = vec![flat.get(n).ok_or(EditError::NothingToAdd)?.1];
        held_by.extend(ancestors(flat, n));
        let triplet = held_by.iter().find(|p| p.role == Role::Triplet);
        match syntax.tail {
            Tail::Triplets => {
                let fixed = syntax.fields.iter().map(|f| match f.len {
                    Len::Fixed(n) => u64::from(f.offset + n),
                    Len::Rest => 0,
                });
                // Fields that may be left out at the end no longer can.
                let before = fixed.max().unwrap_or(0);
                let there = data.end - data.start;
                let missing = match before.checked_sub(there) {
                    Some(n) if n > 0 => {
                        let all = blank(syntax.fields, true);
                        all[all.len() - n as usize..].to_vec()
                    }
                    _ => Vec::new(),
                };
                Ok(Place {
                    at: triplet.map_or(data.end, |t| t.range.end),
                    group: None,
                    missing,
                })
            }
            Tail::Groups(GroupDef {
                length: GroupLength::Leading(size),
                triplets: true,
                ..
            }) => {
                let mut groups = flat
                    .iter()
                    .filter(|(d, p)| *d == 0 && p.role == Role::Group);
                let own = held_by.iter().copied().find(|p| p.role == Role::Group);
                let group = own.or(groups.next_back().map(|&(_, p)| p));
                let group = group.ok_or(EditError::NothingToAdd)?;
                Ok(Place {
                    at: triplet.map_or(group.range.end, |t| t.range.end),
                    group: Some((group.range.start, usize::from(*size))),
                    missing: Vec::new(),
                })
            }
            _ => Err(EditError::NothingToAdd),
        }
    }

    /// What can be added to record `rec` with part `n` selected: what is missing
    /// first, then what the references list, then the other triplets.
    pub fn additions(
        &self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        n: usize,
        cp: CodePage,
    ) -> Result<Vec<(Addition, Expected)>, EditError> {
        let edited = self.record(data, index, rec)?;
        let (bytes, records, at) = self.in_context(data, index, rec, &edited);
        let decoded = decode_in(&bytes, &records, at, cp);
        let flat = decoded.flatten();
        let id = edited.record.id;
        let mut out = Vec::new();
        if registry::sf_syntax(id).is_some_and(|s| group_size(&s.tail, &flat).is_some()) {
            let none = !flat.iter().any(|(d, p)| *d == 0 && p.role == Role::Group);
            let expected = if none {
                Expected::Missing
            } else {
                Expected::Allowed
            };
            out.push((Addition::Group, expected));
        }
        let layout = SfLayout::compute(&bytes, &records[at]).0;
        if let Ok(place) = Self::triplet_place(&flat, n, id, layout.data) {
            // Those already in the record, or in the group the triplet goes in.
            let inside = |p: &Part| match place.group {
                Some((start, _)) => p.range.start >= start && p.range.start <= place.at,
                None => true,
            };
            let there: Vec<(u8, u8)> = flat
                .iter()
                .filter(|(_, p)| p.role == Role::Triplet && inside(p) && p.len() > 2)
                .map(|(_, p)| {
                    let start = p.range.start as usize;
                    let id = bytes[start + 1];
                    (id, if id == 0x02 { bytes[start + 2] } else { 0 })
                })
                .collect();
            let (required, optional) = registry::triplets_of(id).unwrap_or_default();
            for used in &required {
                let expected = match there.contains(used) {
                    true => Expected::Allowed,
                    false => Expected::Missing,
                };
                out.push((triplet_of(*used), expected));
            }
            out.extend(optional.iter().map(|&u| (triplet_of(u), Expected::Allowed)));
            let listed = |id: u8| required.iter().chain(&optional).any(|u| u.0 == id);
            let mut others: Vec<u8> = registry::triplets().iter().map(|t| t.id).collect();
            others.dedup();
            for other in others {
                if !listed(other) && registry::triplet_syntax(other).is_some() {
                    let name = if other == 0x02 { 0x01 } else { 0 };
                    let addition = Addition::Triplet { id: other, name };
                    out.push((addition, Expected::Unlisted));
                }
            }
        }
        out.sort_by_key(|(_, expected)| *expected);
        match out.is_empty() {
            true => Err(EditError::NothingToAdd),
            false => Ok(out),
        }
    }

    /// Adds a triplet or a group, with part `n` selected. Returns the number of the
    /// part added.
    #[allow(clippy::too_many_arguments)]
    pub fn add_part(
        &mut self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        n: usize,
        addition: Addition,
        cp: CodePage,
    ) -> Result<usize, EditError> {
        let edited = self.record(data, index, rec)?;
        let (bytes, records, at) = self.in_context(data, index, rec, &edited);
        let decoded = decode_in(&bytes, &records, at, cp);
        let flat = decoded.flatten();
        let id = edited.record.id;
        let base = records[at].offset;
        let layout = SfLayout::compute(&bytes, &records[at]).0;
        let mut out = edited.bytes.clone();
        let start = match addition {
            Addition::Triplet { id: triplet, name } => {
                let place = Self::triplet_place(&flat, n, id, layout.data)?;
                let new = new_triplet(triplet, name)?;
                if let Some((group, size)) = place.group {
                    let length = (group - base) as usize..(group - base) as usize + size;
                    let now = out[length.clone()]
                        .iter()
                        .fold(0, |n, &b| n << 8 | u64::from(b));
                    let now = now + new.len() as u64;
                    if now >> (8 * size) != 0 {
                        return Err(EditError::FixedSize);
                    }
                    out[length].copy_from_slice(&now.to_be_bytes()[8 - size..]);
                }
                let at = (place.at - base) as usize;
                let start = at + place.missing.len();
                out.splice(at..at, place.missing.into_iter().chain(new));
                start
            }
            Addition::Group => {
                let syntax = registry::sf_syntax(id).ok_or(EditError::NothingToAdd)?;
                let new = new_group(id, &syntax.tail, &flat)?;
                // After the selected one, if any.
                let mut held_by = vec![flat.get(n).ok_or(EditError::NothingToAdd)?.1];
                held_by.extend(ancestors(&flat, n));
                let own = held_by.into_iter().rfind(|p| p.role == Role::Group);
                let at = own.map_or(layout.data.end, |g| g.range.end);
                let at = (at - base) as usize;
                out.splice(at..at, new);
                count_groups(&mut out, &flat, base, 1);
                at
            }
        };
        let changed = with_lengths(out, &edited.record)?;
        let (bytes, records, at) = self.in_context(data, index, rec, &changed);
        let decoded = decode_in(&bytes, &records, at, cp);
        let start = records[at].offset + start as u64;
        let flat = decoded.flatten();
        let new = flat.iter().position(|(_, p)| {
            p.range.start == start && matches!(p.role, Role::Triplet | Role::Group)
        });
        let new = new.ok_or(EditError::NothingToAdd)?;
        self.push(Step::Replace(vec![(rec, changed)]));
        Ok(new)
    }

    /// Removes the triplet or repeating group part `n` is, or is in.
    pub fn remove_part(
        &mut self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        n: usize,
        cp: CodePage,
    ) -> Result<(), EditError> {
        let edited = self.record(data, index, rec)?;
        let (bytes, records, at) = self.in_context(data, index, rec, &edited);
        let decoded = decode_in(&bytes, &records, at, cp);
        let flat = decoded.flatten();
        let mut held_by = vec![flat.get(n).ok_or(EditError::NothingToRemove)?.1];
        held_by.extend(ancestors(&flat, n));
        // A group inside a triplet goes with it: positions, mixing rules.
        let removable = |p: &&Part| match p.role {
            Role::Triplet => true,
            Role::Group => flat.iter().any(|&(d, q)| d == 0 && std::ptr::eq(q, *p)),
            _ => false,
        };
        let i = held_by
            .iter()
            .position(removable)
            .ok_or(EditError::NothingToRemove)?;
        let removed = held_by[i].range.clone();
        let base = records[at].offset;
        let mut out = edited.bytes.clone();
        for holder in &held_by[i + 1..] {
            let Some((length_at, size, _)) = length_of(holder, edited.record.id)? else {
                continue;
            };
            let length_at = (length_at - base) as usize;
            let length = &mut out[length_at..length_at + size];
            let now = length.iter().fold(0, |n, &b| n << 8 | u64::from(b));
            let now = now - (removed.end - removed.start);
            length.copy_from_slice(&now.to_be_bytes()[8 - size..]);
        }
        out.drain((removed.start - base) as usize..(removed.end - base) as usize);
        if held_by[i].role == Role::Group {
            count_groups(&mut out, &flat, base, -1);
        }
        let changed = with_lengths(out, &edited.record)?;
        self.push(Step::Replace(vec![(rec, changed)]));
        Ok(())
    }

    /// The element a record added after `after` would be in, as its Begin; `None`
    /// at the top level.
    pub fn container(&self, index: &Index, after: RecIdx) -> Option<SfId> {
        let (before, at) = self.place_after(after);
        // Begins added there and not ended yet.
        let mut ended = 0;
        for &rec in self
            .placed
            .get(&before)
            .into_iter()
            .flat_map(|p| p[..at].iter().rev())
        {
            let id = self.edited(rec)?.record.id;
            match SfType::of(id) {
                SfType::End => ended += 1,
                SfType::Begin if ended > 0 => ended -= 1,
                SfType::Begin => return Some(id),
                _ => {}
            }
        }
        let last = before.checked_sub(1)?;
        let tree = &index.tree;
        let node = tree.node(tree.node_of(last)?);
        match node.has_end && node.last == Some(last) {
            true => Some(tree.node(node.parent?).id),
            false => Some(node.id),
        }
    }

    /// Types of records that can be added after `after`: those its place takes, then
    /// all others.
    pub fn record_additions(&self, index: &Index, after: RecIdx) -> Vec<(SfId, Expected)> {
        let container = self.container(index, after);
        let holds = container.and_then(registry::contents_of);
        let nop = [NOP];
        let listed: Vec<SfId> = holds
            .unwrap_or_default()
            .iter()
            .chain(&nop)
            .copied()
            .collect();
        let mut out: Vec<_> = listed.iter().map(|&id| (id, Expected::Allowed)).collect();
        let others = registry::sfs().iter().map(|d| d.id);
        // An End comes with its Begin.
        let others = others.filter(|id| !listed.contains(id) && SfType::of(*id) != SfType::End);
        out.extend(others.map(|id| (id, Expected::Unlisted)));
        out
    }

    /// Adds a record of type `id` after `after`, with its End if it is a Begin.
    pub fn add_record(
        &mut self,
        data: &[u8],
        index: &Index,
        after: RecIdx,
        id: SfId,
    ) -> Result<RecIdx, EditError> {
        if self.is_deleted(after) {
            return Err(EditError::Deleted);
        }
        // In the same envelope: behind an RDW, or not.
        let prefix = self.current(data, index, after).record.prefix;
        let prefix = if usize::from(prefix) >= RDW_LEN {
            RDW_LEN as u8 + 1
        } else {
            1
        };
        let mut records = vec![new_record(id, prefix)?];
        let end = SfId([id.0[0], SfType::END_CODE, id.0[2]]);
        if SfType::of(id) == SfType::Begin && registry::sf(end).is_some() {
            records.push(new_record(end, prefix)?);
        }
        let (before, at) = self.place_after(after);
        let new = ADDED | self.added.len() as RecIdx;
        self.push(Step::Insert {
            before,
            at,
            records,
        });
        Ok(new)
    }

    /// Takes out a record added, with all the element it begins or ends. Returns how
    /// many records.
    pub fn remove_added(&mut self, rec: RecIdx) -> Option<usize> {
        let (&before, placed) = self.placed.iter().find(|(_, p)| p.contains(&rec))?;
        let range = self.element_added(placed, rec)?;
        let count = range.len();
        self.push(Step::Remove { before, range });
        Some(count)
    }

    /// Where `rec` is among `placed`, with the element it begins or ends.
    pub(super) fn element_added(&self, placed: &[RecIdx], rec: RecIdx) -> Option<Range<usize>> {
        let i = placed.iter().position(|&r| r == rec)?;
        let ty = |r: RecIdx| self.edited(r).map(|e| SfType::of(e.record.id));
        let matching = |open: SfType, close: SfType, along: Vec<usize>| {
            let mut depth = 0;
            along.into_iter().find(|&k| {
                depth += match ty(placed[k]) {
                    Some(t) if t == open => 1,
                    Some(t) if t == close => -1,
                    _ => 0,
                };
                depth == 0
            })
        };
        let other = match ty(rec)? {
            SfType::Begin => matching(SfType::Begin, SfType::End, (i..placed.len()).collect()),
            SfType::End => matching(SfType::End, SfType::Begin, (0..=i).rev().collect()),
            _ => None,
        };
        let other = other.unwrap_or(i);
        Some(i.min(other)..i.max(other) + 1)
    }

    /// Where a record added after `after` goes: before this record of the file, and
    /// at this position among those added there.
    fn place_after(&self, after: RecIdx) -> (RecIdx, usize) {
        if after < ADDED {
            return (after + 1, 0);
        }
        let mut placed = self.placed.iter();
        let found = placed.find_map(|(&b, p)| Some((b, p.iter().position(|&r| r == after)? + 1)));
        found.unwrap_or((0, 0))
    }
}

/// Adds `change` to the field counting groups, if there is one: it comes before them.
fn count_groups(out: &mut [u8], flat: &[(usize, &Part)], base: u64, change: i16) {
    if let Some((_, count)) = flat.iter().find(|(_, p)| p.label == GROUP_COUNT) {
        let at = (count.range.start - base) as usize;
        let now = u16::from_be_bytes([out[at], out[at + 1]]);
        out[at..at + 2].copy_from_slice(&now.saturating_add_signed(change).to_be_bytes());
    }
}

fn triplet_of((id, name): (u8, u8)) -> Addition {
    Addition::Triplet { id, name }
}

/// Size of a new group as long as the others, if groups can be added.
fn group_size(tail: &Tail, flat: &[(usize, &Part)]) -> Option<usize> {
    let Tail::Groups(group) = tail else {
        return None;
    };
    let top = || flat.iter().filter(|(d, _)| *d == 0).map(|&(_, p)| p);
    match group.length {
        GroupLength::Fixed(n) => Some(usize::from(n)),
        // As its field says, when no group is there to tell.
        GroupLength::Field(_) => {
            let length = top().find(|p| LENGTHS.contains(&p.label.as_ref()))?;
            match length.value {
                Value::Unsigned(n) if n > 0 => Some(n as usize),
                _ => None,
            }
        }
        GroupLength::Leading(_) if group.triplets => Some(0),
        GroupLength::Leading(_) => {
            let there = top().rfind(|p| p.role == Role::Group);
            Some(there.map_or(0, |p| p.len() as usize))
        }
        GroupLength::Counted { .. } | GroupLength::Control => None,
    }
}

fn new_group(id: SfId, tail: &Tail, flat: &[(usize, &Part)]) -> Result<Vec<u8>, EditError> {
    let size = group_size(tail, flat).ok_or(EditError::NothingToAdd)?;
    let Tail::Groups(group) = tail else {
        return Err(EditError::NothingToAdd);
    };
    let mut out = blank(group.fields, false);
    if out.len() < size {
        out = blank(group.fields, true);
        out.resize(size, 0);
    }
    if group.triplets {
        for (triplet, name) in registry::triplets_of(id).unwrap_or_default().0 {
            out.extend(new_triplet(triplet, name)?);
        }
    }
    if let GroupLength::Leading(size) = group.length {
        let size = usize::from(size);
        let length = out.len().to_be_bytes();
        out[..size].copy_from_slice(&length[length.len() - size..]);
    }
    Ok(out)
}

fn new_triplet(id: u8, name: u8) -> Result<Vec<u8>, EditError> {
    let syntax = registry::triplet_syntax(id).ok_or(EditError::NothingToAdd)?;
    let mut out = blank(TRIPLET_HEADER, false);
    // Their offsets count from the header.
    out.extend(blank(syntax.fields, false).iter().skip(2));
    // At least one of what it repeats, if it has nothing else (X'71').
    if let Some(repeat) = syntax.repeat.filter(|_| syntax.fields.is_empty()) {
        out.extend(blank(repeat.fields, false));
    }
    // Text a triplet is there for, even if it may be left out.
    if let Some(last) = syntax
        .fields
        .last()
        .filter(|f| f.len == Len::Rest && !f.mandatory)
        && matches!(last.ty, FieldType::Char | FieldType::Gid)
        && out.len() == usize::from(last.offset)
    {
        out.extend(default_value(last));
    }
    out[0] = out.len() as u8;
    out[1] = id;
    if let Some(qualifier) = syntax.qualifier {
        out[2] = qualifier;
    }
    if id == 0x02 {
        out[2] = name;
    }
    Ok(out)
}

fn new_record(id: SfId, prefix: u8) -> Result<Edited, EditError> {
    let syntax = registry::sf_syntax(id).ok_or(EditError::NothingToAdd)?;
    let required = registry::triplets_of(id).unwrap_or_default().0;
    let mut data = blank(syntax.fields, !required.is_empty());
    if matches!(SfType::of(id), SfType::Begin | SfType::End) {
        data.resize(data.len().max(8), 0);
        let name = NAME.chars().filter_map(|c| CodePage::default().encode(c));
        data.splice(..8, name);
    }
    match &syntax.tail {
        Tail::Triplets => {
            for (triplet, name) in required {
                data.extend(new_triplet(triplet, name)?);
            }
        }
        Tail::Groups(group) => {
            let size = match group.length {
                // Told by a field before the groups: as long as one with all its fields.
                GroupLength::Field(at) => {
                    let size = blank(group.fields, true).len();
                    let field = syntax.fields.iter().find(|f| f.offset == at);
                    if let Some(Len::Fixed(width)) = field.map(|f| f.len) {
                        let (at, width) = (usize::from(at), usize::from(width));
                        let bytes = size.to_be_bytes();
                        data[at..at + width].copy_from_slice(&bytes[bytes.len() - width..]);
                    }
                    Some(size)
                }
                _ => None,
            };
            match size {
                Some(_) => {
                    if let Some(count) = syntax.fields.iter().find(|f| f.name == GROUP_COUNT) {
                        data[usize::from(count.offset) + 1] = 1;
                    }
                    data.extend(blank(group.fields, true));
                }
                None => data.extend(new_group(id, &syntax.tail, &[]).unwrap_or_default()),
            }
        }
        _ => {}
    }
    if syntax.content == Some(Content::Ptoca) {
        data = new_text();
    }
    let mut bytes = vec![0; usize::from(prefix) - 1];
    bytes.push(CARRIAGE_CONTROL);
    bytes.extend([0, 0]);
    bytes.extend(id.0);
    bytes.extend([0, 0, 0]);
    bytes.extend(data);
    let record = Record {
        offset: 0,
        length: 0,
        id,
        flags: 0,
        prefix,
    };
    with_lengths(bytes, &record)
}

/// A text to change and place: at the origin, in the first font of the page
/// (PTOCA p. 49, 51, 86, 115).
fn new_text() -> Vec<u8> {
    let text: Vec<u8> = "New text"
        .chars()
        .filter_map(|c| CodePage::default().encode(c))
        .collect();
    let mut out = vec![0x2B, 0xD3, 4, 0xD3, 0, 0, 4, 0xC7, 0, 0, 3, 0xF1, 1];
    out.extend([text.len() as u8 + 2, 0xDA]);
    out.extend(text);
    out
}

/// Fields with a default value, up to the last mandatory one unless `all`.
fn blank(fields: &[FieldDef], all: bool) -> Vec<u8> {
    let last = fields.iter().rposition(|f| f.mandatory);
    let count = if all {
        fields.len()
    } else {
        last.map_or(0, |i| i + 1)
    };
    let mut out = Vec::new();
    for field in &fields[..count] {
        out.resize(usize::from(field.offset), 0);
        if field.len == Len::Rest && !field.mandatory {
            break;
        }
        out.extend(default_value(field));
    }
    out
}

/// Spaces for names, the first documented code, 1440 units per inch, else zeros.
fn default_value(field: &FieldDef) -> Vec<u8> {
    let cp = CodePage::default();
    let Len::Fixed(size) = field.len else {
        let wide = field.meaning.contains("UTF-16BE");
        return match field.ty {
            FieldType::Char | FieldType::Gid => PLACEHOLDER
                .chars()
                .flat_map(|c| encode(c, wide, TextEncoding::Ebcdic(cp)).unwrap_or_default())
                .collect(),
            _ => vec![0],
        };
    };
    let size = usize::from(size);
    let number = |n: u32| {
        let mut out = vec![0; size.saturating_sub(4)];
        out.extend(&n.to_be_bytes()[4usize.saturating_sub(size)..]);
        out
    };
    match field.ty {
        FieldType::Char | FieldType::Gid if field.meaning.contains("UTF-16BE") => {
            [0x00, 0x20].repeat(size / 2)
        }
        FieldType::Char | FieldType::Gid => vec![0x40; size],
        FieldType::Code([first, ..]) => number(first.0),
        FieldType::Ubin if size == 2 && field.name.ends_with("Units") => number(14_400),
        _ => vec![0; size],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::describe;
    use crate::testutil::{BDT as DOC, BPG, EDT, EPG, SfBuilder, ebcdic, rdw};

    const CP: CodePage = CodePage::Cp500;

    fn id(acronym: &str) -> SfId {
        registry::sf_by_acronym(acronym).unwrap().id
    }

    fn saved(edits: &Edits, data: &[u8], index: &Index) -> (Vec<u8>, Index) {
        let mut out = Vec::new();
        let mut save = edits.save(data, index);
        while !save.advance(data, 11, &mut out).unwrap().is_complete() {}
        assert_eq!(save.progress().done, out.len() as u64);
        let copy = Index::build(&out);
        (out, copy)
    }

    /// `acronym content` of each record.
    fn outline(data: &[u8], index: &Index) -> Vec<String> {
        let records = index.records.iter().enumerate();
        records
            .map(|(i, r)| {
                let acronym = registry::sf(r.id).map_or("LIN", |d| d.acronym);
                let content = describe(data, &index.records, i, CP, 40).unwrap_or_default();
                format!("{acronym} {content}").trim_end().to_owned()
            })
            .collect()
    }

    fn document() -> Vec<u8> {
        let one = |id: [u8; 3], name: &str| SfBuilder::new(id).data(&ebcdic(name)).build();
        [
            one(DOC, "DOC"),
            one(BPG, "P1"),
            one(EPG, "P1"),
            one(EDT, "DOC"),
        ]
        .concat()
    }

    /// Every record type starts valid, on its own, and so does every triplet
    /// anywhere it is listed.
    #[test]
    fn all_additions_decode() {
        let data = document();
        let index = Index::build(&data);
        for def in registry::sfs() {
            let mut edits = Edits::default();
            if SfType::of(def.id) == SfType::End {
                continue;
            }
            let new = edits.add_record(&data, &index, 1, def.id).unwrap();
            let check = |edits: &Edits, what: &str| {
                let edited = edits.edited(new).unwrap();
                let decoded = decode_in(&edited.bytes, &[edited.record], 0, CP);
                let parts = decoded.flatten();
                let unparsed = parts.iter().any(|(_, p)| p.role == Role::Unparsed);
                // Filled in later: descriptors and data of objects, and fonts.
                let object = registry::sf_syntax(def.id).unwrap();
                let alone = object.content.is_some_and(|c| c != Content::Ptoca)
                    || matches!(object.tail, Tail::Controlled(_));
                assert!(
                    alone || (decoded.anomalies.is_empty() && !unparsed),
                    "{} {what}: {:?}",
                    def.acronym,
                    decoded.anomalies
                );
            };
            check(&edits, "new");
            let Ok(additions) = edits.additions(&data, &index, new, 0, CP) else {
                continue;
            };
            for (addition, expected) in additions {
                assert_ne!(expected, Expected::Missing, "{}", def.acronym);
                let n = edits.add_part(&data, &index, new, 0, addition, CP);
                let n = n.unwrap_or_else(|e| panic!("{} {addition:?}: {e}", def.acronym));
                check(&edits, &format!("{addition:?}"));
                let with = edits.edited(new).unwrap().clone();
                edits.remove_part(&data, &index, new, n, CP).unwrap();
                check(&edits, "removed");
                assert!(edits.edited(new).unwrap().bytes.len() < with.bytes.len());
                edits.undo();
                assert_eq!(edits.edited(new), Some(&with));
                edits.undo();
            }
        }
    }

    #[test]
    fn records_are_added_where_asked() {
        let data = document();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        // After the BPG: in the page.
        assert_eq!(edits.container(&index, 1), Some(id("BPG")));
        assert_eq!(edits.container(&index, 2), Some(id("BDT")));
        assert_eq!(edits.container(&index, 3), None);
        let text = edits.add_record(&data, &index, 1, id("BPT")).unwrap();
        assert_eq!(edits.container(&index, text), Some(id("BPT")));
        let ptx = edits.add_record(&data, &index, text, id("PTX")).unwrap();
        // After the End just added: in the page again.
        let end = text + 1;
        assert_eq!(edits.container(&index, end), Some(id("BPG")));
        let tag = edits.add_record(&data, &index, end, id("TLE")).unwrap();
        edits.add_record(&data, &index, 2, id("BPG")).unwrap();
        edits.add_record(&data, &index, 3, id("NOP")).unwrap();
        let all = [
            "BDT DOC",
            "BPG P1",
            "BPT NEW00001",
            "PTX New text",
            "EPT NEW00001",
            "TLE NEW = NEW",
            "EPG P1",
            "BPG NEW00001",
            "EPG NEW00001",
            "EDT DOC",
            "NOP",
        ];
        let (out, copy) = saved(&edits, &data, &index);
        assert!(copy.anomalies.is_empty());
        assert_eq!(outline(&out, &copy), all);
        assert_eq!(edits.len(), 7);

        // What is listed there comes first.
        let additions = edits.record_additions(&index, 1);
        assert_eq!(additions[0], (id("BAG"), Expected::Allowed));
        let unlisted = additions.iter().find(|a| a.0 == id("BPG")).unwrap();
        assert_eq!(unlisted.1, Expected::Unlisted);

        // Changed as any other, its End renamed with it.
        let n = {
            let e = edits.edited(text).unwrap();
            let decoded = decode_in(&e.bytes, &[e.record], 0, CP);
            decoded
                .flatten()
                .iter()
                .position(|(_, p)| p.label == "PTdoName")
                .unwrap()
        };
        let name = FieldValue::Text("TEXT1".into());
        edits.set_field(&data, &index, text, n, &name, CP).unwrap();
        let ebcdic_cp = TextEncoding::Ebcdic(CP);
        edits
            .set_text(&data, &index, ptx, 0, "Hello", ebcdic_cp)
            .unwrap();
        let (out, copy) = saved(&edits, &data, &index);
        assert_eq!(
            outline(&out, &copy)[2..5],
            ["BPT TEXT1", "PTX Hello", "EPT TEXT1"]
        );

        // Taken out with what it holds, and back.
        assert_eq!(edits.remove_added(text), Some(3));
        let (out, copy) = saved(&edits, &data, &index);
        assert_eq!(
            outline(&out, &copy)[1..4],
            ["BPG P1", "TLE NEW = NEW", "EPG P1"]
        );
        edits.undo();
        assert_eq!(edits.remove_added(tag), Some(1));
        edits.undo();
        assert_eq!(edits.len(), 7);
        while edits.undo().is_some() {}
        assert!(edits.is_empty());
        assert_eq!(saved(&edits, &data, &index).0, data);
    }

    #[test]
    fn what_is_added_goes_with_what_holds_it() {
        let data = document();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        let inside = edits.add_record(&data, &index, 1, id("NOP")).unwrap();
        let after = edits.add_record(&data, &index, 2, id("NOP")).unwrap();
        edits.delete(1..3);
        assert!(edits.is_deleted(inside) && !edits.is_deleted(after));
        let (out, copy) = saved(&edits, &data, &index);
        assert_eq!(outline(&out, &copy), ["BDT DOC", "NOP", "EDT DOC"]);
        edits.restore(1);
        assert!(!edits.is_deleted(inside));
        // Records deleted one by one leave what is between them.
        edits.delete(1..2);
        edits.delete(2..3);
        assert!(!edits.is_deleted(inside));
        let (out, copy) = saved(&edits, &data, &index);
        assert_eq!(outline(&out, &copy), ["BDT DOC", "NOP", "NOP", "EDT DOC"]);
    }

    #[test]
    fn added_behind_an_rdw() {
        let mut data = rdw(&ebcdic("LINE"));
        data.extend(rdw(&SfBuilder::new(DOC).data(&ebcdic("DOC")).build()));
        data.extend(rdw(&SfBuilder::new(EDT).data(&ebcdic("DOC")).build()));
        let index = Index::build_with(&data, crate::Envelope::Rdw);
        let mut edits = Edits::default();
        edits.add_record(&data, &index, 0, id("NOP")).unwrap();
        edits.add_record(&data, &index, 1, id("TLE")).unwrap();
        let (out, _) = saved(&edits, &data, &index);
        let copy = Index::build_with(&out, crate::Envelope::Rdw);
        assert!(copy.anomalies.is_empty());
        let expected = ["LIN LINE", "NOP", "BDT DOC", "TLE NEW = NEW", "EDT DOC"];
        assert_eq!(outline(&out, &copy), expected);
    }

    #[test]
    fn triplets_go_after_the_selected_one() {
        // An EPG without its optional name: written, for a triplet to follow.
        let mut data = SfBuilder::new(BPG).data(&ebcdic("P1")).build();
        data.extend(SfBuilder::new(EPG).build());
        let index = Index::build(&data);
        let mut edits = Edits::default();
        let comment = Addition::Triplet { id: 0x65, name: 0 };
        let name = Addition::Triplet {
            id: 0x02,
            name: 0x01,
        };
        edits.add_part(&data, &index, 1, 0, name, CP).unwrap();
        assert_eq!(
            edits.edited(1).unwrap().bytes[9..19],
            [0, 0, 0, 0, 0, 0, 0, 0, 7, 2].map(|b| if b == 0 { 0x40 } else { b })
        );
        let first = edits.add_part(&data, &index, 0, 0, comment, CP).unwrap();
        let second = edits.add_part(&data, &index, 0, first, name, CP).unwrap();
        assert!(second > first);
        // Between the two, from a field of the first.
        edits
            .add_part(
                &data,
                &index,
                0,
                first + 2,
                Addition::Triplet { id: 0x83, name: 0 },
                CP,
            )
            .unwrap();
        let bytes = &edits.edited(0).unwrap().bytes;
        let ids: Vec<u8> = {
            let e = edits.edited(0).unwrap();
            let decoded = decode_in(&e.bytes, &[e.record], 0, CP);
            let triplets = decoded.parts.iter().filter(|p| p.role == Role::Triplet);
            triplets
                .map(|p| bytes[p.range.start as usize + 1])
                .collect()
        };
        assert_eq!(ids, [0x65, 0x83, 0x02]);
        let nothing = edits.remove_part(&data, &index, 0, 0, CP);
        assert_eq!(nothing, Err(EditError::NothingToRemove));
    }
}
