//! [`ValidationError`]: why a catalog can't run.

use rupa_core::dialect::DialectId;
use rupa_sql::RenderError;

use super::LoweringPanicked;
use crate::fold::{FoldError, PlanSource};
use crate::{Engine, EnumColumnError, ScriptError, Version, VersionError};

/// A catalog cannot represent a canonical immutable artifact set.
#[must_use]
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum ValidationError {
    /// Invalid explicit stream identifier.
    #[error("migration stream must be nonempty and contain no whitespace or control characters")]
    InvalidStream,
    /// The version does not follow the configured grammar.
    #[error(transparent)]
    Version(#[from] VersionError),
    /// Two artifacts of one kind claim the same version.
    #[error("duplicate migration version {0}")]
    Duplicate(Version),
    /// A snapshot with no incremental at or below its version, so nothing
    /// for it to stand for.
    #[error("snapshot {0} covers no incremental at or below its version")]
    EmptySnapshot(Version),
    /// A snapshot that declares a down body. A snapshot is never undone:
    /// the incrementals it covers never ran individually.
    #[error("snapshot {0} declares a down body; snapshots are never undone")]
    ReversibleSnapshot(Version),
    /// A snapshot whose plan has a [`Plan::commit`](crate::Plan::commit): a
    /// fresh target gets all of a snapshot or nothing.
    #[error("snapshot {0} commits within its plan; a snapshot is one transaction")]
    SnapshotCommit(Version),
    /// A down plan with a [`Plan::commit`](crate::Plan::commit). An undo is
    /// one transaction, so a failed one leaves the installation as it was.
    #[error("migration {0} commits within its down plan; an undo is one transaction")]
    DownCommit(Version),
    /// An invalid or duplicate logical input path.
    #[error("invalid or duplicate artifact input path {0:?}")]
    InputPath(String),
    /// A declared source contains a lone carriage return.
    #[error("artifact input {0:?} contains a lone carriage return")]
    Source(String),
    /// A planned migration whose plan or down plan has no operations, or
    /// nothing but commits, such
    /// as a truncated builder chain; recording it would make the completed
    /// plan a changed checksum wherever the empty one already ran.
    #[error("planned migration {0} has no operations")]
    EmptyPlan(String),
    /// A schema operation the session's dialect cannot express. Boxed to keep
    /// run errors small.
    #[error(transparent)]
    Schema(Box<RenderError>),
    /// A script refused by the session dialect's grammar before dispatch.
    #[error(transparent)]
    Script(#[from] ScriptError),
    /// The selected session cannot execute the artifact's policy.
    #[error("migration {0}: the session cannot execute this artifact's policy")]
    Unsupported(String),
    /// A DSL lowering panicked computing an artifact's checksum on the
    /// session's dialect.
    #[error(transparent)]
    Lowering(#[from] LoweringPanicked),
    /// A MySQL `RENAME COLUMN` of a column that a CHECK constraint other
    /// than rupa's own length check uses. MySQL cannot rename a column a
    /// check uses, and rupa rewrites only its own `length(col) = N` and
    /// `length(col) <= N` checks around the rename, never a user's. Refused
    /// at apply time before anything was sent, so nothing changed.
    #[error(
        "cannot rename column {column:?} of table {table:?} on MySQL: CHECK constraint {constraint:?} uses it; drop or rewrite that check in a native step"
    )]
    CheckedRename {
        /// The table whose column was to be renamed.
        table: String,
        /// The column's current name.
        column: String,
        /// The CHECK constraint that uses the column.
        constraint: String,
    },
    /// A column that a step on its enum can't change. Refused at apply time
    /// before anything was sent, so nothing changed. Boxed to keep run
    /// errors small.
    #[error(transparent)]
    EnumColumn(Box<EnumColumnError>),
    /// A native operation of another engine than the session's.
    #[error("a native {} script cannot run on a {dialect:?} session", .engine.as_str())]
    Native {
        /// The engine the script is written for.
        engine: Engine,
        /// The session's dialect.
        dialect: DialectId,
    },
    /// A step that can't follow what the migrations before it leave behind:
    /// it uses something an earlier one dropped, makes something an earlier
    /// one made, or drops a type a column still uses. Found from the catalog
    /// alone, before anything was sent. Boxed to keep run errors small.
    #[error(transparent)]
    Conflict(Box<FoldError<PlanSource>>),
}

impl From<RenderError> for ValidationError {
    fn from(error: RenderError) -> Self {
        Self::Schema(Box::new(error))
    }
}

impl From<EnumColumnError> for ValidationError {
    fn from(error: EnumColumnError) -> Self {
        Self::EnumColumn(Box::new(error))
    }
}

impl From<FoldError<PlanSource>> for ValidationError {
    fn from(error: FoldError<PlanSource>) -> Self {
        Self::Conflict(Box::new(error))
    }
}
