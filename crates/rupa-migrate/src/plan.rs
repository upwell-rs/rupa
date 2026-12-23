use std::borrow::Cow;

use rupa_core::Column;
use rupa_core::custom::CustomType;
use rupa_core::entity::Relation;
use rupa_core::ir::TableRef;
use rupa_core::schema::{
    ColumnDef, Constraint, ConstraintKind, Index, SchemaOp, Table, TypeChange, TypeKind, TypeRef,
};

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
#[must_use]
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

    /// `CREATE TYPE` of an enum or a composite, as its PostgreSQL name and
    /// labels or fields declare it:
    /// `create_type(OrderStatus::TYPE)` for a `#[derive(EnumValue)]` or
    /// `#[derive(Composite)]` type. MySQL and SQLite have no types to create,
    /// so there it runs nothing, and a composite's step warns of that.
    pub fn create_type(self, ty: &CustomType) -> Self {
        self.schema(SchemaOp::CreateType(*ty))
    }

    /// `ALTER TYPE` `ty` with `change`, such as
    /// [`TypeChange::AddValue`]. Never `CASCADE`.
    ///
    /// On MySQL and SQLite a new or renamed label changes the columns that
    /// the plans up to this step made of the enum, and of sets of it: MySQL
    /// restates each with its new labels, and a rename updates the rows. A
    /// column that is missing or has other labels than the plans say is
    /// refused before any of them changes, with
    /// [`EnumColumnError`](crate::EnumColumnError). If those plans may not
    /// tell of a column, the step runs with
    /// [`Warning::UnknownEnumColumns`](crate::Warning::UnknownEnumColumns).
    pub fn alter_type(self, ty: impl Into<TypeRef>, change: TypeChange) -> Self {
        self.schema(SchemaOp::AlterType {
            ty: ty.into(),
            change,
        })
    }

    /// Renames `ty`, a type of `kind`, to `to` within its schema. Runs
    /// nothing on MySQL and SQLite.
    pub fn rename_type(self, ty: impl Into<TypeRef>, kind: TypeKind, to: &'static str) -> Self {
        self.schema(SchemaOp::RenameType {
            ty: ty.into(),
            kind,
            to,
        })
    }

    /// `DROP TYPE` `ty`, a type of `kind`. PostgreSQL refuses it while
    /// anything uses the type; it is never `CASCADE`. MySQL and SQLite run
    /// nothing, and an enum that a column still uses is refused there too. The
    /// sets of the enum stay as they are, and later steps on a type of the
    /// name leave them alone.
    pub fn drop_type(self, ty: impl Into<TypeRef>, kind: TypeKind) -> Self {
        self.schema(SchemaOp::DropType {
            ty: ty.into(),
            kind,
        })
    }

    /// Ends the transaction the operations so far run in and starts the next,
    /// such as between adding a value to a PostgreSQL enum and using it. Each
    /// such part of the plan commits with its own row in the journal, so a
    /// failed or interrupted migration keeps the parts that committed, and
    /// the next apply continues with the first that didn't. Until it has
    /// finished, nothing else runs and nothing is reverted.
    ///
    /// A later part must not need what only the session holds, such as a
    /// temporary table of an earlier one: another session may run it.
    ///
    /// A part without operations is no part, so a commit at the start or the
    /// end of the plan, or after another one, does nothing. Under
    /// [`Policy::NonTransactional`](crate::Policy::NonTransactional), and so
    /// on MySQL, no commit does anything. The checksum covers every commit as
    /// it is written. A down plan or a snapshot with one is refused when the
    /// catalog is built.
    ///
    /// ```
    /// # use rupa_migrate::{Engine, Plan};
    /// Plan::new()
    ///     .native(Engine::Postgres, "ALTER TYPE order_status ADD VALUE 'paid'")
    ///     .commit()
    ///     .sql("UPDATE orders SET status = 'paid' WHERE paid_at IS NOT NULL");
    /// ```
    pub fn commit(self) -> Self {
        self.then(Operation::Commit)
    }

    /// The operations of each transaction, in execution order. None is empty.
    pub(crate) fn parts(&self) -> impl Iterator<Item = &[Operation]> {
        self.operations
            .split(|operation| *operation == Operation::Commit)
            .filter(|part| !part.is_empty())
    }

    /// Whether a commit is among the operations.
    pub(crate) fn commits(&self) -> bool {
        self.operations.contains(&Operation::Commit)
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
