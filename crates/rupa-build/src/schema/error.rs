//! Why a schema can't be turned into Rust types.

use rupa_migrate::Engine;

/// A schema, or the options for it, can't be turned into Rust types.
///
/// Tables are written `table` or `schema.table`, as the options name them.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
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
    #[error("the option {option} `{text}` isn't {expected}: {source}")]
    Option {
        /// The option and where it is set.
        option: String,
        /// The text given.
        text: String,
        /// What it should be.
        expected: Expected,
        /// The parser's error.
        #[source]
        source: syn::Error,
    },
    /// An attribute option is one rupa writes itself.
    #[error("the attribute `{0}` is one rupa writes; use the table and column options instead")]
    ReservedAttribute(String),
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
