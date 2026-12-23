//! What SQLite keeps as text, which both the reader and the fold make out.

#[cfg(feature = "schema")]
mod definition;
mod references;

#[cfg(feature = "schema")]
pub(crate) use definition::Definition;
pub(crate) use references::resolve_references;
