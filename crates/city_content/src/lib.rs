//! Lädt alle Content-Definitionen aus RON-Dateien.
//!
//! **Einzige Stelle im Projekt, die RON-Dateien liest.** Andere Crates
//! erhalten Inhalte ausschließlich über die [`Registry`].

mod defs;
mod registry;

pub use defs::{NeedDef, NeedsFile};
pub use registry::{ContentError, Registry};
