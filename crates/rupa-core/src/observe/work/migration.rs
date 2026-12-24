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
    kind: &'static str,
}

impl SchemaChange {
    /// Describes `op`, run on `dialect`.
    pub const fn of(dialect: DialectId, op: &SchemaOp) -> Self {
        let kind = match op {
            SchemaOp::CreateTable { .. } => "create_table",
            SchemaOp::DropTable { .. } => "drop_table",
            SchemaOp::RenameTable { .. } => "rename_table",
            SchemaOp::AddColumn { .. } => "add_column",
            SchemaOp::DropColumn { .. } => "drop_column",
            SchemaOp::RenameColumn { .. } => "rename_column",
            SchemaOp::CreateIndex { .. } => "create_index",
            SchemaOp::DropIndex { .. } => "drop_index",
            SchemaOp::AddConstraint { .. } => "add_constraint",
            SchemaOp::DropConstraint { .. } => "drop_constraint",
            SchemaOp::CommentTable { .. } => "comment_table",
            SchemaOp::CommentColumn { .. } => "comment_column",
            SchemaOp::CreateType { .. } => "create_type",
            SchemaOp::AlterType { .. } => "alter_type",
            SchemaOp::RenameType { .. } => "rename_type",
            SchemaOp::DropType { .. } => "drop_type",
        };

        Self { dialect, kind }
    }

    /// The database's dialect.
    pub const fn dialect(self) -> DialectId {
        self.dialect
    }

    /// The kind of the change, such as `create_table`.
    pub const fn kind(self) -> &'static str {
        self.kind
    }
}
