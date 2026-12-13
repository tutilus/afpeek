//! Ouverture d'un fichier AFP par mappage mémoire : le fichier n'est jamais
//! chargé entièrement, le système charge les pages à la demande.

use std::{fs::File, io, path::Path};

use memmap2::Mmap;

pub struct AfpFile {
    mmap: Mmap,
}

impl AfpFile {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY : le fichier est ouvert en lecture seule. S'il est modifié par un
        // autre processus pendant la lecture, le contenu vu peut être incohérent :
        // c'est accepté pour un outil d'exploration.
        let mmap = unsafe { Mmap::map(&file)? };
        Ok(Self { mmap })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.mmap
    }
}
