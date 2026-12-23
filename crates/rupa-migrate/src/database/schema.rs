//! A whole schema and the types it declares.

use super::{DatabaseColumn, DatabaseObject, DatabaseTable};
use crate::Engine;

/// What a database holds, apart from its rows.
///
/// Names in the connection's own namespace (PostgreSQL's current schema,
/// MySQL's selected database, SQLite's `main`) have no `schema`; every other
/// name carries the one it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseSchema {
    /// The engine the database runs on.
    pub engine: Engine,
    /// The enum, composite and domain types, ordered by schema and name.
    /// Only PostgreSQL has them.
    pub types: Vec<DatabaseType>,
    /// The tables, ordered by schema and name.
    pub tables: Vec<DatabaseTable>,
    /// Whatever else has a name, such as views, functions and triggers, in
    /// the order of [`DatabaseObject`].
    pub objects: Vec<DatabaseObject>,
}

impl DatabaseSchema {
    /// An empty schema of `engine`.
    pub const fn new(engine: Engine) -> Self {
        Self {
            engine,
            types: Vec::new(),
            tables: Vec::new(),
            objects: Vec::new(),
        }
    }
}

/// A type declared with `CREATE TYPE` or `CREATE DOMAIN`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DatabaseType {
    /// The schema, if it isn't the connection's own.
    pub schema: Option<String>,
    /// The type name.
    pub name: String,
    /// What the type is made of.
    pub kind: DatabaseTypeKind,
    /// The comment the database stores with the type.
    pub comment: Option<String>,
    /// The `--` lines above the type in the script that creates it, which a
    /// database doesn't have.
    pub docs: Option<String>,
}

impl DatabaseType {
    /// The type `name` in the connection's own schema, without a comment.
    pub fn new(name: impl Into<String>, kind: DatabaseTypeKind) -> Self {
        Self {
            schema: None,
            name: name.into(),
            kind,
            comment: None,
            docs: None,
        }
    }
}

/// What a declared type is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DatabaseTypeKind {
    /// An enum, with its labels in declaration order.
    Enum(Vec<String>),
    /// A composite type, with its attributes in order.
    Composite(Vec<DatabaseColumn>),
    /// A domain. The column, named like the domain, has its base type and
    /// the domain's own nullability and default.
    Domain(Box<DatabaseColumn>),
}
