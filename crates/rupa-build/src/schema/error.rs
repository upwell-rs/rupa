//! Why a schema can't be turned into Rust types.

use rupa_migrate::Engine;

/// A schema, or the options for it, can't be turned into Rust types.
///
/// Tables are written `table` or `schema.table`, as the options name them.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum SchemaError {
    /// The options are for another engine than the schema's.
    #[error("the schema options are for {options:?}, but the schema is from {schema:?}")]
    Engine {
        /// The options' engine.
        options: Engine,
        /// The schema's engine.
        schema: Engine,
    },
    /// An option names a table the schema doesn't have.
    #[error("the schema options name the table `{0}`, which the schema doesn't have")]
    UnknownTable(String),
    /// An option names a column the table doesn't have.
    #[error("the schema options name the column `{table}.{column}`, which the table doesn't have")]
    UnknownColumn {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// A table is skipped and also given options.
    #[error("the table `{0}` is skipped, so its table options would never be used")]
    SkippedTable(String),
    /// A table without an entity takes no derives, attributes or
    /// capabilities.
    #[error(
        "the table `{0}` becomes a `table!` marker, since it has no primary key of one to four \
         columns, and a marker takes no derive, attribute or capabilities"
    )]
    Marker(String),
    /// A column's database type has no Rust type.
    #[error(
        "the column `{table}.{column}` has the type `{declared}`, which has no Rust type; \
         set one with `ColumnOptions::ty` or `SchemaOptions::database_type`"
    )]
    UnmappedType {
        /// The table.
        table: String,
        /// The column.
        column: String,
        /// The type as the database spells it.
        declared: String,
    },
    /// A name doesn't give a Rust identifier.
    #[error("the {what} `{name}` gives no Rust name; set one with `{option}`")]
    NoName {
        /// What is named: a table or a column.
        what: Named,
        /// The table, or `table.column`.
        name: String,
        /// The option that names it.
        option: &'static str,
    },
    /// Two tables, or two columns of one, give the same Rust name.
    #[error(
        "the {what}s `{first}` and `{second}` both give the Rust name `{rust}`; \
         set another for one with `{option}`"
    )]
    Collision {
        /// What collides: tables or columns.
        what: Named,
        /// The Rust name.
        rust: String,
        /// The first table, or `table.column`.
        first: String,
        /// The second.
        second: String,
        /// The option that renames one.
        option: &'static str,
    },
    /// An option's text isn't what it should be.
    #[error("the option `{option}`{scope} is `{text}`, which isn't {expected}: {source}")]
    Option {
        /// The option, such as `TableOptions::name`.
        option: &'static str,
        /// What the option is set for.
        scope: OptionScope,
        /// The text given.
        text: String,
        /// What it should be.
        expected: Expected,
        /// The parser's error.
        #[source]
        source: syn::Error,
    },
    /// Two derives of different paths have the same name, such as
    /// `serde::Serialize` and `other::Serialize`, or a derive is named like
    /// one rupa writes (`Debug`, `Clone`, `Entity`) but is another.
    #[error(
        "the derives `{first}` and `{second}` have the same name, so one would hide the other; \
         derive only one of them"
    )]
    DeriveClash {
        /// The derive given or written first.
        first: String,
        /// The derive given after it.
        second: String,
    },
    /// An attribute option is one rupa writes itself.
    #[error("the attribute `{0}` is one rupa writes; use the table and column options instead")]
    ReservedAttribute(String),
}

/// What an option is set for, as [`SchemaError::Option`] reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OptionScope {
    /// Every table: an option of [`SchemaOptions`](super::SchemaOptions).
    Schema,
    /// Columns of a database type:
    /// [`SchemaOptions::database_type`](super::SchemaOptions::database_type).
    DatabaseType(String),
    /// A table, written `table` or `schema.table`.
    Table(String),
    /// A column of a table.
    Column {
        /// The table, written `table` or `schema.table`.
        table: String,
        /// The column.
        column: String,
    },
}

/// Written after the option's name: nothing for the schema, otherwise
/// `for` or `of` and what the option is set for.
impl std::fmt::Display for OptionScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Schema => Ok(()),
            Self::DatabaseType(declared) => write!(f, " for `{declared}`"),
            Self::Table(table) => write!(f, " of `{table}`"),
            Self::Column { table, column } => write!(f, " of `{table}.{column}`"),
        }
    }
}

/// What a name or collision is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Named {
    /// A table, and the type made for it.
    Table,
    /// A column, and the field made for it.
    Column,
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Table => "table",
            Self::Column => "column",
        })
    }
}

/// What an option's text should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Expected {
    /// A Rust type.
    Type,
    /// The path of a derive macro.
    Derive,
    /// One or more outer attributes.
    Attribute,
    /// A Rust identifier.
    Identifier,
}

impl std::fmt::Display for Expected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Type => "a Rust type",
            Self::Derive => "the path of a derive macro",
            Self::Attribute => "one or more outer attributes",
            Self::Identifier => "a Rust identifier",
        })
    }
}
