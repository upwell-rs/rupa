use std::borrow::Cow;

use rupa_core::Column;
use rupa_core::entity::Relation;
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, Constraint, ConstraintKind, Index, SchemaOp, Table};

use crate::{Engine, Operation};

/// The ordered operations of a planned migration: SQL scripts and portable
/// schema changes, in any mix.
///
/// ```ignore
/// Plan::new()
///     .create_table(Table::of::<Tag>())
///     .add_column(Note::SLUG)
///     .create_index(Index::on("notes_slug", Note::SLUG).unique())
///     .sql("UPDATE notes SET slug = lower(title)")
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    operations: Vec<Operation>,
}

impl Plan {
    /// An empty plan.
    pub const fn new() -> Self {
        Self {
            operations: Vec::new(),
        }
    }

    /// The operations, in execution order.
    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    /// Appends `operation`.
    pub fn then(mut self, operation: Operation) -> Self {
        self.operations.push(operation);

        self
    }

    /// Appends a dialect-native script.
    pub fn sql(self, sql: &'static str) -> Self {
        self.then(Operation::Sql(sql))
    }

    /// Appends a schema change.
    pub fn schema(self, op: SchemaOp) -> Self {
        self.then(Operation::Schema(op))
    }

    /// `CREATE TABLE`.
    pub fn create_table(self, table: Table) -> Self {
        self.schema(SchemaOp::CreateTable(table))
    }

    /// `DROP TABLE`.
    pub fn drop_table(self, table: TableRef) -> Self {
        self.schema(SchemaOp::DropTable(table))
    }

    /// Renames `table` to `to`, within its schema.
    pub fn rename_table(self, table: TableRef, to: &'static str) -> Self {
        self.schema(SchemaOp::RenameTable { table, to })
    }

    /// Adds the column a field handle describes to its relation's table.
    pub fn add_column<E: Relation, T, K>(self, column: Column<E, T, K>) -> Self {
        self.add_column_to(E::TABLE, ColumnDef::of(column))
    }

    /// Adds `column` to `table`.
    pub fn add_column_to(self, table: TableRef, column: ColumnDef) -> Self {
        self.schema(SchemaOp::AddColumn { table, column })
    }

    /// Drops `column` from `table`.
    pub fn drop_column(self, table: TableRef, column: &'static str) -> Self {
        self.schema(SchemaOp::DropColumn { table, column })
    }

    /// Renames column `from` of `table` to `to`.
    pub fn rename_column(self, table: TableRef, from: &'static str, to: &'static str) -> Self {
        self.schema(SchemaOp::RenameColumn { table, from, to })
    }

    /// `CREATE [UNIQUE] INDEX`.
    pub fn create_index(self, index: impl Into<Index>) -> Self {
        self.schema(SchemaOp::CreateIndex(index.into()))
    }

    /// Drops index `name` of `table`.
    pub fn drop_index(self, table: TableRef, name: &'static str) -> Self {
        self.schema(SchemaOp::DropIndex { table, name })
    }

    /// Adds `constraint` to `table`. SQLite cannot, and refuses the plan.
    pub fn add_constraint(self, table: TableRef, constraint: impl Into<Constraint>) -> Self {
        self.schema(SchemaOp::AddConstraint {
            table,
            constraint: constraint.into(),
        })
    }

    /// Drops constraint `name` of `table`. SQLite cannot, and refuses the
    /// plan.
    pub fn drop_constraint(
        self,
        table: TableRef,
        name: &'static str,
        kind: ConstraintKind,
    ) -> Self {
        self.schema(SchemaOp::DropConstraint { table, name, kind })
    }

    /// Sets the comment of `table`, or removes it with `None`. SQLite stores
    /// no comments and runs nothing.
    pub fn comment_table(self, table: TableRef, comment: Option<&'static str>) -> Self {
        self.schema(SchemaOp::CommentTable { table, comment })
    }

    /// Sets the comment of a column of `table` to the one `column` carries,
    /// or removes it when it carries none. SQLite stores no comments and runs
    /// nothing.
    ///
    /// `column` must be the column as it exists. PostgreSQL reads only its
    /// name and comment, but MySQL restates the column (`MODIFY COLUMN`): a
    /// type, nullability, default or identity that differs from the existing
    /// column's is applied too, and what a [`ColumnDef`] cannot express, such
    /// as a collation or `ON UPDATE CURRENT_TIMESTAMP`, is lost. Its `UNIQUE`
    /// constraint and length check are left out and stay as they are. See
    /// [`ColumnDef::comment`].
    pub fn comment_column(self, table: TableRef, column: ColumnDef) -> Self {
        self.schema(SchemaOp::CommentColumn { table, column })
    }

    /// Appends a script for `engine` only. The plan knows nothing about it
    /// but its engine: validating or running the plan for another engine is
    /// refused before anything executes. Dialect modules build these, such
    /// as `PgPlanExt` (`rupa_migrate::postgres`) for PostgreSQL extensions.
    pub fn native(self, engine: Engine, sql: impl Into<Cow<'static, str>>) -> Self {
        self.then(Operation::Native {
            engine,
            sql: sql.into(),
        })
    }
}
