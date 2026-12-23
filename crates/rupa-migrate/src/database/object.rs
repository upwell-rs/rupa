//! What a database holds by name beside its tables and types.

use std::fmt;

/// Something with a name that is neither a table nor a type.
///
/// What belongs to another thing isn't one: a sequence that a column owns, or
/// what a PostgreSQL extension installed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct DatabaseObject {
    /// What it is.
    pub kind: ObjectKind,
    /// The schema, if it isn't the connection's own. A PostgreSQL trigger has
    /// the one of its table; a schema and an extension have none.
    pub schema: Option<String>,
    /// The name.
    pub name: String,
    /// The types a PostgreSQL function, procedure or aggregate takes, as
    /// `format_type` spells them: they are part of its name.
    pub arguments: Option<Vec<String>>,
    /// The table or view a trigger is on.
    pub table: Option<String>,
}

impl DatabaseObject {
    /// The object `name` in the connection's own schema, without arguments
    /// or a table.
    pub fn new(kind: ObjectKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            schema: None,
            name: name.into(),
            arguments: None,
            table: None,
        }
    }
}

impl fmt::Display for DatabaseObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} `", self.kind)?;

        if self.kind == ObjectKind::Trigger {
            write!(f, "{}`", self.name)?;

            return match (&self.schema, &self.table) {
                (Some(schema), Some(table)) => write!(f, " on table `{schema}.{table}`"),
                (None, Some(table)) => write!(f, " on table `{table}`"),
                (_, None) => Ok(()),
            };
        }

        if let Some(schema) = &self.schema {
            write!(f, "{schema}.")?;
        }

        f.write_str(&self.name)?;

        if let Some(arguments) = &self.arguments {
            write!(f, "({})", arguments.join(", "))?;
        }

        f.write_str("`")
    }
}

/// What a [`DatabaseObject`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ObjectKind {
    /// A PostgreSQL schema. The connection's own and `public` aren't listed.
    Schema,
    /// A function.
    Function,
    /// A procedure.
    Procedure,
    /// An aggregate function of PostgreSQL.
    Aggregate,
    /// A PostgreSQL sequence that no column owns.
    Sequence,
    /// A view.
    View,
    /// A materialized view of PostgreSQL.
    MaterializedView,
    /// A trigger.
    Trigger,
    /// A scheduled event of MySQL.
    Event,
    /// A PostgreSQL extension, apart from `plpgsql`, which every database
    /// has.
    Extension,
}

impl ObjectKind {
    /// What the kind is called.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Schema => "schema",
            Self::Function => "function",
            Self::Procedure => "procedure",
            Self::Aggregate => "aggregate",
            Self::Sequence => "sequence",
            Self::View => "view",
            Self::MaterializedView => "materialized view",
            Self::Trigger => "trigger",
            Self::Event => "event",
            Self::Extension => "extension",
        }
    }

    /// The kind called `name`.
    #[cfg(all(feature = "schema", any(feature = "sync", feature = "async")))]
    pub(crate) fn named(name: &str) -> Option<Self> {
        [
            Self::Schema,
            Self::Function,
            Self::Procedure,
            Self::Aggregate,
            Self::Sequence,
            Self::View,
            Self::MaterializedView,
            Self::Trigger,
            Self::Event,
            Self::Extension,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }

    /// Whether PostgreSQL tells two of this kind apart by their arguments.
    #[cfg(feature = "schema")]
    pub(crate) const fn is_routine(self) -> bool {
        matches!(self, Self::Function | Self::Procedure | Self::Aggregate)
    }
}

impl fmt::Display for ObjectKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests;
