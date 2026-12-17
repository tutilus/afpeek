//! Extraction from the UI: the menu of what can be written, and the copy in
//! progress, a slice per loop iteration.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use afpeek_core::{CodePage, Extraction, Format, Index, NodeId, Progress, extract::base_name};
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
    extraction: Extraction,
}

impl Export {
    /// Creates the file; never over an existing one, which may be the source.
    pub fn new(path: &str, index: &Index, (node, format): Choice, cp: CodePage) -> Result<Self> {
        if path.trim().is_empty() {
            bail!("no file name");
        }
        let extraction = Extraction::new(index, node, format, cp)
            .context("its end is not indexed yet, try again later")?;
        let path = PathBuf::from(path.trim());
        let file = File::create_new(&path).with_context(|| path.display().to_string())?;
        Ok(Self {
            path,
            file,
            extraction,
        })
    }

    pub fn progress(&self) -> Progress {
        self.extraction.progress()
    }

    pub fn missing_end(&self) -> bool {
        self.extraction.missing_end
    }

    /// Writes one more slice.
    pub fn advance(&mut self, data: &[u8], index: &Index, budget: usize) -> Result<Progress> {
        let mut out = std::io::BufWriter::new(&self.file);
        let progress = self.extraction.advance(data, index, budget, &mut out)?;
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
