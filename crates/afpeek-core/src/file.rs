//! Memory-mapped AFP file: pages are loaded on demand, never the whole file.

use std::{fs::File, io, path::Path};

use memmap2::Mmap;

pub struct AfpFile {
    mmap: Mmap,
}

impl AfpFile {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: read-only mapping. A concurrent writer may show inconsistent
        // content, which is acceptable for an explorer.
        let mmap = unsafe { Mmap::map(&file)? };
        Ok(Self { mmap })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.mmap
    }
}
