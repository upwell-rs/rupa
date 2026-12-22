//! What folding refuses: [`FoldError`] and its [`FoldErrorKind`], and the
//! [`SchemaObject`] and [`PlanSource`] they name.

use std::error::Error as StdError;
use std::fmt;

use rupa_sql::RenderError;

use crate::Version;

/// Something with a name in a schema, which a migration creates, changes,
/// uses or drops. A sub-object names its table or type without the schema.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaObject {
    /// A table.
    Table {
        /// Its schema, if a migration names one.
        schema: Option<String>,
        /// Its name.
        name: String,
    },
    /// A column of a table.
    Column {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// An index of a table.
    Index {
        /// The table.
        table: String,
        /// The index.
        name: String,
    },
    /// A `CHECK` or `UNIQUE` constraint of a table.
    Constraint {
        /// The table.
        table: String,
        /// The constraint.
        name: String,
    },
    /// An enum or a composite type.
    Type {
        /// Its schema, if a migration names one.
        schema: Option<String>,
        /// Its name.
        name: String,
    },
    /// A label of an enum.
    Label {
        /// The enum.
        ty: String,
        /// The label.
        label: String,
    },
    /// A field of a composite type.
    Attribute {
        /// The composite type.
        ty: String,
        /// The field.
        name: String,
    },
}

impl fmt::Display for SchemaObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Table { schema, name } => qualified(f, "table", schema.as_deref(), name),
            Self::Column { table, column } => write!(f, "column `{column}` of table `{table}`"),
            Self::Index { table, name } => write!(f, "index `{name}` of table `{table}`"),
            Self::Constraint { table, name } => {
                write!(f, "constraint `{name}` of table `{table}`")
            }
            Self::Type { schema, name } => qualified(f, "type", schema.as_deref(), name),
            Self::Label { ty, label } => write!(f, "label `{label}` of type `{ty}`"),
            Self::Attribute { ty, name } => write!(f, "field `{name}` of type `{ty}`"),
        }
    }
}

/// Writes a `kind` of thing by its name, with its schema if it has one.
fn qualified(
    f: &mut fmt::Formatter<'_>,
    kind: &str,
    schema: Option<&str>,
    name: &str,
) -> fmt::Result {
    match schema {
        Some(schema) => write!(f, "{kind} `{schema}.{name}`"),
        None => write!(f, "{kind} `{name}`"),
    }
}

/// A plan of a catalog's migration: the one it applies, or the one that
/// undoes it.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlanSource {
    /// The plan of the migration.
    Up(Version),
    /// The down plan of the migration.
    Down(Version),
}

impl fmt::Display for PlanSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Up(version) => write!(f, "migration {version}"),
            Self::Down(version) => write!(f, "the down plan of migration {version}"),
        }
    }
}

/// Why a step can't follow what the migrations before it leave behind, or
/// can't be folded. `M` names a migration: the source given to
/// [`Folder::plan`](crate::Folder::plan), or a catalog's [`PlanSource`].
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone, thiserror::Error)]
pub enum FoldErrorKind<M> {
    /// The step uses something an earlier step dropped.
    #[error("{object} was dropped by {by}")]
    Dropped {
        /// What the step uses.
        object: SchemaObject,
        /// The migration that dropped it.
        by: M,
    },
    /// The step uses something under a name an earlier step renamed.
    #[error("{object} was renamed to `{to}` by {by}")]
    Renamed {
        /// What the step uses, by its old name.
        object: SchemaObject,
        /// The new name.
        to: String,
        /// The migration that renamed it.
        by: M,
    },
    /// The step creates something that exists.
    #[error("{object} exists already, created by {by}")]
    Exists {
        /// What the step creates.
        object: SchemaObject,
        /// The migration that created it.
        by: M,
    },
    /// The step drops a type that a column or a field still uses.
    #[error("{object} is still used by {user}")]
    InUse {
        /// The type.
        object: SchemaObject,
        /// The column or field that uses it.
        user: SchemaObject,
    },
    /// The step uses a name no earlier migration creates. Only a schema
    /// that is folded refuses it: a database can hold things its migrations
    /// didn't make.
    #[error("no earlier migration creates {object}")]
    Unknown {
        /// What the step uses.
        object: SchemaObject,
    },
    /// A step whose changes rupa can't read yet: a SQL or native step.
    #[error("rupa can't read what the step changes")]
    Unreadable,
    /// The engine has no spelling for a type or an expression of the step.
    #[error("the engine can't write the step")]
    Render(#[source] Box<RenderError>),
}

/// A step of a migration that can't be folded: where it is, and why.
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct FoldError<M = String> {
    /// The migration with the step.
    pub migration: M,
    /// The step's position in its plan, from 1.
    pub step: usize,
    /// Why it can't be folded.
    pub kind: Box<FoldErrorKind<M>>,
}

impl<M: fmt::Display> fmt::Display for FoldError<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, step {}: {}", self.migration, self.step, self.kind)
    }
}

impl<M: fmt::Debug + fmt::Display> StdError for FoldError<M> {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self.kind.as_ref() {
            FoldErrorKind::Render(error) => Some(error.as_ref()),
            _ => None,
        }
    }
}

impl<M> FoldErrorKind<M> {
    /// The same refusal, naming migrations by `name`.
    pub(crate) fn map<N>(self, name: impl Fn(M) -> N) -> FoldErrorKind<N> {
        match self {
            Self::Dropped { object, by } => FoldErrorKind::Dropped {
                object,
                by: name(by),
            },
            Self::Renamed { object, to, by } => FoldErrorKind::Renamed {
                object,
                to,
                by: name(by),
            },
            Self::Exists { object, by } => FoldErrorKind::Exists {
                object,
                by: name(by),
            },
            Self::InUse { object, user } => FoldErrorKind::InUse { object, user },
            Self::Unknown { object } => FoldErrorKind::Unknown { object },
            Self::Unreadable => FoldErrorKind::Unreadable,
            Self::Render(error) => FoldErrorKind::Render(error),
        }
    }
}

impl<M> From<RenderError> for FoldErrorKind<M> {
    fn from(error: RenderError) -> Self {
        Self::Render(Box::new(error))
    }
}
