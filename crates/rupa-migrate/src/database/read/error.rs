//! Why a schema could not be read.

use rupa_core::DialectId;
use rupa_core::error::ErrorKind;
use rupa_core::exec::ExecError;
use rupa_core::observe::Failure;
use rupa_sql::script::SplitError;

/// Reading the schema of a database failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum ReadError<E: std::error::Error + 'static> {
    /// A query of the database's catalog failed. A session inside a
    /// migration run refuses them.
    #[error("reading the database's catalog failed: {0}")]
    Database(#[source] E),
    /// The session's dialect has no catalog to read.
    #[error("the schema of a {} database cannot be read", .0.as_str())]
    Dialect(DialectId),
    /// The MySQL connection has no database selected.
    #[error("the connection has no database selected")]
    NoDatabase,
    /// The object was not there when the queries before looked for it: another
    /// connection changed the schema while it was read.
    #[error("the schema changed while it was read: {0:?} was not there before")]
    Changed(String),
    /// The catalog describes the object in a way rupa does not know.
    #[error("the catalog reports {found:?} for {object:?}, which rupa does not know")]
    Unexpected {
        /// The object the catalog describes.
        object: String,
        /// What it reports.
        found: String,
    },
    /// The definition SQLite stores for an index cannot be tokenized.
    #[error("the definition of index {index:?} cannot be read")]
    Definition {
        /// The index.
        index: String,
        /// Why not.
        source: SplitError,
    },
}

impl<E: ExecError> Failure for ReadError<E> {
    fn failure_kind(&self) -> ErrorKind {
        match self {
            Self::Database(source) => source.kind(),
            _ => ErrorKind::Other,
        }
    }
}
