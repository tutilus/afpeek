//! Files written from the UI, a slice per loop iteration: an extraction, with the
//! menu of what can be extracted, or the file with its pending changes.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use afpeek_core::{
    CodePage, Edits, Extraction, Format, Index, NodeId, Progress, RawEdits, edit::Save,
    extract::base_name, raw::RawSave,
};
use anyhow::{Context, Result, bail};

/// A node and the format it can be written in.
pub type Choice = (NodeId, Format);

/// What can be extracted around the selected node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub choices: Vec<Choice>,
    pub selected: usize,
}

impl Menu {
    /// Choices for `node`, then for what holds it. `None` if there are none.
    pub fn new(index: &Index, node: NodeId) -> Option<Self> {
        let nodes = index.tree.ancestors(node);
        let choices: Vec<_> = nodes
            .flat_map(|n| Format::of(index, n).into_iter().map(move |f| (n, f)))
            .collect();
        (!choices.is_empty()).then_some(Self {
            choices,
            selected: 0,
        })
    }

    pub fn current(&self) -> Choice {
        self.choices[self.selected]
    }
}

/// What a format writes, in the menu.
pub fn describe(format: Format, extension: &str) -> String {
    match format {
        Format::Document => "as a document, with the resources".to_owned(),
        Format::Records => "its records only, Begin to End".to_owned(),
        Format::Resource => "the resource, without its BRS and ERS".to_owned(),
        Format::Content => format!("the object it contains (.{extension})"),
        Format::Text => "its text (UTF-8)".to_owned(),
    }
}

/// Proposed file, in the current directory: `statement-page-4.afp`.
pub fn proposed_path(
    source: &str,
    data: &[u8],
    index: &Index,
    (node, format): Choice,
    cp: CodePage,
) -> String {
    let stem = Path::new(source)
        .file_stem()
        .map_or("afp".into(), |s| s.to_string_lossy());
    let name = base_name(&index.tree, node, cp);
    let extension = format.extension(data, index, node);
    format!("{stem}-{name}.{extension}")
}

/// A file being written.
#[derive(Debug)]
pub struct Export {
    pub path: PathBuf,
    file: File,
    work: Work,
}

#[derive(Debug)]
enum Work {
    Extraction(Extraction),
    Save(Save),
    Raw(RawSave),
}

/// Creates the file; never over an existing one, which may be the source.
fn create(path: &str) -> Result<(PathBuf, File)> {
    if path.trim().is_empty() {
        bail!("no file name");
    }
    let path = PathBuf::from(path.trim());
    let file = File::create_new(&path).with_context(|| path.display().to_string())?;
    Ok((path, file))
}

impl Export {
    pub fn new(path: &str, index: &Index, (node, format): Choice, cp: CodePage) -> Result<Self> {
        let extraction = Extraction::new(index, node, format, cp)
            .context("its end is not indexed yet, try again later")?;
        let (path, file) = create(path)?;
        let work = Work::Extraction(extraction);
        Ok(Self { path, file, work })
    }

    /// The whole file, with the changes made so far.
    pub fn save(path: &str, data: &[u8], index: &Index, edits: &Edits) -> Result<Self> {
        let (path, file) = create(path)?;
        let work = Work::Save(edits.save(data, index));
        Ok(Self { path, file, work })
    }

    /// The file with its bytes changed.
    pub fn save_raw(path: &str, edits: &RawEdits) -> Result<Self> {
        let (path, file) = create(path)?;
        let work = Work::Raw(edits.save());
        Ok(Self { path, file, work })
    }

    /// Whether this is a whole file, which can be opened in place of this one.
    pub fn is_save(&self) -> bool {
        !matches!(self.work, Work::Extraction(_))
    }

    pub fn is_raw(&self) -> bool {
        matches!(self.work, Work::Raw(_))
    }

    /// What was saved, as an [`Edits::revision`].
    pub fn revision(&self) -> Option<u64> {
        match &self.work {
            Work::Save(save) => Some(save.revision),
            Work::Extraction(_) | Work::Raw(_) => None,
        }
    }

    pub fn progress(&self) -> Progress {
        match &self.work {
            Work::Extraction(e) => e.progress(),
            Work::Save(s) => s.progress(),
            Work::Raw(s) => s.progress(),
        }
    }

    pub fn missing_end(&self) -> bool {
        matches!(&self.work, Work::Extraction(e) if e.missing_end)
    }

    /// Writes one more slice.
    pub fn advance(&mut self, data: &[u8], index: &Index, budget: usize) -> Result<Progress> {
        let mut out = std::io::BufWriter::new(&self.file);
        let progress = match &mut self.work {
            Work::Extraction(e) => e.advance(data, index, budget, &mut out)?,
            Work::Save(s) => s.advance(data, budget, &mut out)?,
            Work::Raw(s) => s.advance(data, budget, &mut out)?,
        };
        std::io::Write::flush(&mut out)?;
        Ok(progress)
    }

    pub fn written(&self) -> u64 {
        self.file.metadata().map_or(0, |m| m.len())
    }

    /// Removes the partial file.
    pub fn cancel(self) -> PathBuf {
        let Self { path, file, .. } = self;
        // Closed first: Windows does not remove open files.
        drop(file);
        let _ = fs::remove_file(&path);
        path
    }
}
