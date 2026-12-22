//! Tables and what they are made of.

use rupa_core::schema::ColumnType;

/// A table.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseTable {
    /// The schema, if it isn't the connection's own.
    pub schema: Option<String>,
    /// The table name.
    pub name: String,
    /// The columns, in order.
    pub columns: Vec<DatabaseColumn>,
    /// The primary key's column names, in key order; empty without one.
    pub primary_key: Vec<String>,
    /// The foreign keys.
    pub foreign_keys: Vec<DatabaseForeignKey>,
    /// The unique constraints. MySQL doesn't tell one from a unique index,
    /// so every unique index over whole columns is listed here there.
    pub uniques: Vec<DatabaseUnique>,
    /// The indexes, without those that back the primary key or a unique
    /// constraint. MySQL also lists the one it makes for a foreign key.
    pub indexes: Vec<DatabaseIndex>,
    /// The comment the database stores with the table.
    pub comment: Option<String>,
    /// The `--` lines above the table in the script that creates it, which a
    /// database doesn't have.
    pub docs: Option<String>,
}

impl DatabaseTable {
    /// The table `name` in the connection's own schema, with nothing in it.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema: None,
            name: name.into(),
            columns: Vec::new(),
            primary_key: Vec::new(),
            foreign_keys: Vec::new(),
            uniques: Vec::new(),
            indexes: Vec::new(),
            comment: None,
            docs: None,
        }
    }
}

/// A column of a table, an attribute of a composite type, or the base of a
/// domain.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseColumn {
    /// The column name.
    pub name: String,
    /// The type as the database spells it.
    pub declared: String,
    /// The type as rupa knows it.
    pub ty: DatabaseColumnType,
    /// Whether the column admits `NULL`. The columns of a primary key never
    /// do, although SQLite accepts `NULL` in some of them.
    pub nullable: bool,
    /// How the database supplies a value an insert leaves out, if it does.
    pub supplied: Option<Supplied>,
    /// The comment the database stores with the column.
    pub comment: Option<String>,
    /// The `--` lines above the column in the script that creates it, and the
    /// one after it on its line, which a database doesn't have.
    pub docs: Option<String>,
}

impl DatabaseColumn {
    /// A nullable column without a default or a comment.
    pub fn new(
        name: impl Into<String>,
        declared: impl Into<String>,
        ty: DatabaseColumnType,
    ) -> Self {
        Self {
            name: name.into(),
            declared: declared.into(),
            ty,
            nullable: true,
            supplied: None,
            comment: None,
            docs: None,
        }
    }
}

/// The type of a column as rupa knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DatabaseColumnType {
    /// A type every driver of the engine reads and writes.
    Known(ColumnType),
    /// One of [`DatabaseSchema::types`](super::DatabaseSchema::types).
    Named {
        /// The type's schema, if it isn't the connection's own.
        schema: Option<String>,
        /// The type name.
        name: String,
    },
    /// A MySQL `ENUM`, with its labels in order.
    Enum(Vec<String>),
    /// A MySQL `SET`, with its labels in order.
    Set(Vec<String>),
    /// A PostgreSQL array of the type.
    Array(Box<Self>),
    /// A type rupa has no Rust type for.
    Unknown,
}

/// How the database supplies the value of a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Supplied {
    /// An identity column, MySQL's `AUTO_INCREMENT` or SQLite's
    /// `INTEGER PRIMARY KEY`.
    Identity,
    /// A generated column, computed from others and never written.
    Computed,
    /// A default other than `NULL`, which a PostgreSQL `serial` has too.
    Default,
}

/// A foreign key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseForeignKey {
    /// The constraint name; `None` on SQLite, which doesn't report it.
    pub name: Option<String>,
    /// The referencing columns, in the referenced columns' order.
    pub columns: Vec<String>,
    /// The referenced table's schema, if it isn't the connection's own.
    pub schema: Option<String>,
    /// The referenced table.
    pub table: String,
    /// The referenced columns. Empty if a SQLite key names none and its
    /// table doesn't exist.
    pub references: Vec<String>,
    /// What deleting a referenced row does.
    pub on_delete: DatabaseReferentialAction,
    /// What changing a referenced key does.
    pub on_update: DatabaseReferentialAction,
}

impl DatabaseForeignKey {
    /// An unnamed key onto `references` of `table` in the connection's own
    /// schema, without actions.
    pub fn new(columns: Vec<String>, table: impl Into<String>, references: Vec<String>) -> Self {
        Self {
            name: None,
            columns,
            schema: None,
            table: table.into(),
            references,
            on_delete: DatabaseReferentialAction::NoAction,
            on_update: DatabaseReferentialAction::NoAction,
        }
    }
}

/// What a foreign key does with its rows when the referenced one changes.
/// Has every action a database can report, where
/// [`ReferentialAction`](crate::schema::ReferentialAction) has those a plan
/// can write.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DatabaseReferentialAction {
    /// Fail at the end of the statement.
    #[default]
    NoAction,
    /// Fail immediately.
    Restrict,
    /// Delete or change the referencing rows too.
    Cascade,
    /// Set the referencing columns to `NULL`.
    SetNull,
    /// Set the referencing columns to their defaults.
    SetDefault,
}

/// A unique constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseUnique {
    /// The constraint name; `None` on SQLite, which doesn't report it.
    pub name: Option<String>,
    /// The columns, in order.
    pub columns: Vec<String>,
}

impl DatabaseUnique {
    /// An unnamed constraint over `columns`.
    pub const fn new(columns: Vec<String>) -> Self {
        Self {
            name: None,
            columns,
        }
    }
}

/// An index.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseIndex {
    /// The index name.
    pub name: String,
    /// Whether the index enforces that its key is unique.
    pub unique: bool,
    /// The parts of the key, in order.
    pub parts: Vec<DatabaseIndexPart>,
    /// The condition of a partial index, as the database spells it.
    pub predicate: Option<String>,
}

impl DatabaseIndex {
    /// An index over `parts` that is neither unique nor partial.
    pub fn new(name: impl Into<String>, parts: Vec<DatabaseIndexPart>) -> Self {
        Self {
            name: name.into(),
            unique: false,
            parts,
            predicate: None,
        }
    }
}

/// One part of an index key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DatabaseIndexPart {
    /// A whole column.
    Column(String),
    /// The first `length` characters or bytes of a MySQL column.
    Prefix {
        /// The column name.
        column: String,
        /// How much of it is indexed.
        length: u32,
    },
    /// An expression, as the database spells it.
    Expression(String),
}

impl DatabaseIndexPart {
    /// The column, if the part is a whole one.
    pub(crate) fn column(&self) -> Option<&str> {
        match self {
            Self::Column(column) => Some(column),
            _ => None,
        }
    }
}
