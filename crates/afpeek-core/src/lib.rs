//! Cœur d'afpeek : lecture, indexation et décodage de fichiers AFP (MO:DCA).
//!
//! Aucune dépendance à une interface : le TUI, et plus tard le CLI et le MCP,
//! s'appuient uniquement sur cette bibliothèque.

pub mod file;
pub mod index;
pub mod introducer;

pub use file::AfpFile;
pub use index::{Anomaly, Index, SfEntry};
pub use introducer::{Introducer, SfId};
