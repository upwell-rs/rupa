//! What is reported about migrations: [`MigrationRun`], [`MigrationInfo`] and
//! [`SchemaChange`].

use std::fmt;

use crate::dialect::DialectId;
use crate::schema::SchemaOp;

/// A migration command run on a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct MigrationRun<'a> {
    /// The database's dialect.
    pub dialect: DialectId,
    /// The stream of the migrations, if the command names one.
    pub stream: Option<&'a str>,
    /// What the run does.
    pub command: MigrationCommand,
}

impl<'a> MigrationRun<'a> {
    /// A run of `command`.
    pub const fn new(
        dialect: DialectId,
        stream: Option<&'a str>,
        command: MigrationCommand,
    ) -> Self {
        Self {
            dialect,
            stream,
            command,
        }
    }
}

/// What a migration run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MigrationCommand {
    /// Applies pending migrations.
    Apply,
    /// Undoes applied migrations.
    Revert,
    /// Records how an interrupted migration ended.
    Recover,
    /// Records migrations a database already has.
    Adopt,
    /// Reads which migrations are applied.
    Inspect,
    /// Reads the database's schema.
    ReadSchema,
}

impl MigrationCommand {
    /// The command as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::Revert => "revert",
            Self::Recover => "recover",
            Self::Adopt => "adopt",
            Self::Inspect => "inspect",
            Self::ReadSchema => "read_schema",
        }
    }
}

/// One migration that is applied or undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct MigrationInfo<'a> {
    /// The database's dialect.
    pub dialect: DialectId,
    /// The migration's stream.
    pub stream: &'a str,
    /// The migration's version.
    pub version: MigrationVersion,
    /// Whether it is applied or undone.
    pub direction: MigrationDirection,
}

impl<'a> MigrationInfo<'a> {
    /// `version` of `stream`, run in `direction`.
    pub const fn new(
        dialect: DialectId,
        stream: &'a str,
        version: MigrationVersion,
        direction: MigrationDirection,
    ) -> Self {
        Self {
            dialect,
            stream,
            version,
            direction,
        }
    }
}

/// Whether a migration is applied or undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MigrationDirection {
    /// It is applied.
    Apply,
    /// It is undone.
    Undo,
}

impl MigrationDirection {
    /// The direction as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::Undo => "undo",
        }
    }
}

/// A migration's version, written with at least `digits` digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationVersion {
    number: u64,
    digits: usize,
}

impl MigrationVersion {
    /// The version `number`, padded with zeros to `digits` digits.
    pub const fn new(number: u64, digits: usize) -> Self {
        Self { number, digits }
    }
}

impl fmt::Display for MigrationVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:0digits$}", self.number, digits = self.digits)
    }
}

/// A schema change of a migration: its kind, without the names of what it
/// changes, which a migration may make at run time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaChange {
    dialect: DialectId,
    kind: SchemaChangeKind,
}

impl SchemaChange {
    /// Describes `op`, run on `dialect`.
    pub const fn of(dialect: DialectId, op: &SchemaOp) -> Self {
        Self {
            dialect,
            kind: SchemaChangeKind::of(op),
        }
    }

    /// The database's dialect.
    pub const fn dialect(self) -> DialectId {
        self.dialect
    }

    /// The kind of the change.
    pub const fn kind(self) -> SchemaChangeKind {
        self.kind
    }
}

/// What a schema change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SchemaChangeKind {
    /// Creates a table.
    CreateTable,
    /// Drops a table.
    DropTable,
    /// Renames a table.
    RenameTable,
    /// Adds a column.
    AddColumn,
    /// Drops a column.
    DropColumn,
    /// Renames a column.
    RenameColumn,
    /// Creates an index.
    CreateIndex,
    /// Drops an index.
    DropIndex,
    /// Adds a constraint.
    AddConstraint,
    /// Drops a constraint.
    DropConstraint,
    /// Comments on a table.
    CommentTable,
    /// Comments on a column.
    CommentColumn,
    /// Creates a type.
    CreateType,
    /// Alters a type.
    AlterType,
    /// Renames a type.
    RenameType,
    /// Drops a type.
    DropType,
}

impl SchemaChangeKind {
    /// What `op` does.
    pub const fn of(op: &SchemaOp) -> Self {
        match op {
            SchemaOp::CreateTable { .. } => Self::CreateTable,
            SchemaOp::DropTable { .. } => Self::DropTable,
            SchemaOp::RenameTable { .. } => Self::RenameTable,
            SchemaOp::AddColumn { .. } => Self::AddColumn,
            SchemaOp::DropColumn { .. } => Self::DropColumn,
            SchemaOp::RenameColumn { .. } => Self::RenameColumn,
            SchemaOp::CreateIndex { .. } => Self::CreateIndex,
            SchemaOp::DropIndex { .. } => Self::DropIndex,
            SchemaOp::AddConstraint { .. } => Self::AddConstraint,
            SchemaOp::DropConstraint { .. } => Self::DropConstraint,
            SchemaOp::CommentTable { .. } => Self::CommentTable,
            SchemaOp::CommentColumn { .. } => Self::CommentColumn,
            SchemaOp::CreateType { .. } => Self::CreateType,
            SchemaOp::AlterType { .. } => Self::AlterType,
            SchemaOp::RenameType { .. } => Self::RenameType,
            SchemaOp::DropType { .. } => Self::DropType,
        }
    }

    /// The kind as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CreateTable => "create_table",
            Self::DropTable => "drop_table",
            Self::RenameTable => "rename_table",
            Self::AddColumn => "add_column",
            Self::DropColumn => "drop_column",
            Self::RenameColumn => "rename_column",
            Self::CreateIndex => "create_index",
            Self::DropIndex => "drop_index",
            Self::AddConstraint => "add_constraint",
            Self::DropConstraint => "drop_constraint",
            Self::CommentTable => "comment_table",
            Self::CommentColumn => "comment_column",
            Self::CreateType => "create_type",
            Self::AlterType => "alter_type",
            Self::RenameType => "rename_type",
            Self::DropType => "drop_type",
        }
    }
}
