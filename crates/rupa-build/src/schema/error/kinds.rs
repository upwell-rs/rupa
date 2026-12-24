//! What a [`SchemaError`](super::SchemaError) is about: an option's scope,
//! a name and what a text should be.

/// What an option is set for, as [`SchemaError::Option`](super::SchemaError::Option) reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OptionScope {
    /// Every table: an option of [`SchemaOptions`](crate::SchemaOptions).
    Schema,
    /// Columns of a database type:
    /// [`SchemaOptions::database_type`](crate::SchemaOptions::database_type).
    DatabaseType(String),
    /// A table, written `table` or `schema.table`.
    Table(String),
    /// An enum or a composite type, by its name in the options.
    Type(String),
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
            Self::Table(table) | Self::Type(table) => write!(f, " of `{table}`"),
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
    /// A type: a table, an enum or a composite, and the type made for it.
    Type,
    /// An enum's label, and the variant made for it.
    Label,
    /// An attribute of a composite type, and the field made for it.
    Attribute,
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Table => "table",
            Self::Column => "column",
            Self::Type => "type",
            Self::Label => "label",
            Self::Attribute => "attribute",
        })
    }
}

/// A part of a `schema_change!` that
/// [`SchemaError::UnknownStep`](super::SchemaError::UnknownStep) reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UnknownPart {
    /// A step.
    Step,
    /// The position of a new label.
    Position,
    /// What a type is.
    TypeKind,
    /// The type of a column or field.
    ColumnType,
    /// A column's type that names a type the migration created.
    CreatedType,
    /// What an attribute for generated code is of.
    AttributePlace,
    /// An `on_delete` action.
    OnDelete,
    /// A change of a type.
    TypeChange,
    /// A column's default.
    ColumnDefault,
}

impl std::fmt::Display for UnknownPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Step => "step",
            Self::Position => "position",
            Self::TypeKind => "kind of type",
            Self::ColumnType => "column type",
            Self::CreatedType => "created type",
            Self::AttributePlace => "place for an attribute",
            Self::OnDelete => "`on_delete` action",
            Self::TypeChange => "change of a type",
            Self::ColumnDefault => "column default",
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
