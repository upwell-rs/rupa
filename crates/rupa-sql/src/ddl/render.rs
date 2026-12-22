//! The script writer: one [`Ddl`] per operation, and the identifier helpers.

use rupa_core::ir::TableRef;
use rupa_core::schema::SchemaOp;
use rupa_core::{Dialect, DialectId};

use super::column::KeyForm;
use super::custom::CurrentLabels;
use crate::writer::{ColumnNames, Syntax};
use crate::{RenderError, syntax_for};

/// Renders `op` for `dialect` as one script, without a trailing `;`.
///
/// The script is one statement, except for PostgreSQL, where `; COMMENT ON ..`
/// follows a `CREATE TABLE` or `ADD COLUMN` for each comment, and for a
/// comment-only operation on SQLite, which is an SQL comment that runs
/// nothing. A type's step on a dialect without types of one's own is empty:
/// there is no type to change. What an enum's step changes there in the
/// columns that use it depends on the steps before it, so `rupa-migrate`
/// adds that. Run it as a script, never as a single prepared statement.
///
/// A column of an enum lists the labels the enum was declared with.
pub fn render_schema(op: &SchemaOp, dialect: &dyn Dialect) -> Result<String, RenderError> {
    render_schema_with(op, dialect, &|_| None)
}

/// Renders `op` as [`render_schema`] does, but a column of an enum `labels`
/// knows lists the labels it gives: those earlier steps left the type with.
/// Not public API.
#[doc(hidden)]
pub fn render_schema_with<'a>(
    op: &SchemaOp,
    dialect: &'a dyn Dialect,
    labels: CurrentLabels<'a>,
) -> Result<String, RenderError> {
    let mut ddl = Ddl {
        target: dialect,
        dialect: dialect.id(),
        syntax: syntax_for(dialect)?,
        sql: String::new(),
        names: None,
        labels,
    };

    ddl.op(op)?;

    Ok(ddl.sql)
}

/// One script being written.
pub(super) struct Ddl<'a> {
    pub(super) target: &'a dyn Dialect,
    pub(super) dialect: DialectId,
    pub(super) syntax: &'static dyn Syntax,
    pub(super) sql: String,
    /// The columns' names, when an expression is folded into a schema.
    pub(super) names: Option<&'a ColumnNames<'a>>,
    /// The labels each enum has when the script runs.
    pub(super) labels: CurrentLabels<'a>,
}

impl Ddl<'_> {
    fn op(&mut self, op: &SchemaOp) -> Result<(), RenderError> {
        match op {
            SchemaOp::CreateTable(table) => self.create_table(table)?,
            SchemaOp::DropTable(table) => {
                self.sql.push_str("DROP TABLE ");
                self.table(*table);
            }
            SchemaOp::RenameTable { table, to } => {
                self.alter(*table);
                self.sql.push_str(" RENAME TO ");

                if self.dialect == DialectId::MySql {
                    self.table(TableRef { name: to, ..*table });
                } else {
                    self.ident(to);
                }
            }
            SchemaOp::AddColumn { table, column } => {
                self.addable(column)?;
                self.alter(*table);
                self.sql.push_str(" ADD COLUMN ");
                self.column(*table, column, KeyForm::Plain)?;
                self.comments(*table, None, std::slice::from_ref(column))?;
            }
            SchemaOp::DropColumn { table, column } => {
                self.alter(*table);
                self.sql.push_str(" DROP COLUMN ");
                self.ident(column);
            }
            SchemaOp::RenameColumn { table, from, to } => {
                self.alter(*table);
                self.sql.push_str(" RENAME COLUMN ");
                self.ident(from);
                self.sql.push_str(" TO ");
                self.ident(to);
            }
            SchemaOp::CreateIndex(index) => self.create_index(index)?,
            SchemaOp::DropIndex { table, name } => {
                self.sql.push_str("DROP INDEX ");

                if self.dialect == DialectId::MySql {
                    self.ident(name);
                    self.sql.push_str(" ON ");
                    self.table(*table);
                } else {
                    self.table(TableRef { name, ..*table });
                }
            }
            SchemaOp::AddConstraint { table, constraint } => {
                self.add_constraint(*table, constraint)?;
            }
            SchemaOp::DropConstraint { table, name, kind } => {
                self.drop_constraint(*table, name, *kind)?;
            }
            SchemaOp::CommentTable { table, comment } => self.comment_table(*table, *comment)?,
            SchemaOp::CommentColumn { table, column } => self.comment_column(*table, column)?,
            SchemaOp::CreateType(ty) => self.create_type(ty)?,
            SchemaOp::AlterType { ty, change } => self.alter_type(*ty, change)?,
            SchemaOp::RenameType { ty, to, .. } => self.rename_type(*ty, to),
            SchemaOp::DropType { ty, .. } => self.drop_type(*ty),
        }

        Ok(())
    }

    pub(super) fn alter(&mut self, table: TableRef) {
        self.sql.push_str("ALTER TABLE ");
        self.table(table);
    }

    pub(super) fn table(&mut self, table: TableRef) {
        if let Some(schema) = table.schema {
            self.ident(schema);
            self.sql.push('.');
        }

        self.ident(table.name);
    }

    pub(super) fn idents(&mut self, names: &[&'static str]) {
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            self.ident(name);
        }
    }

    pub(super) fn ident(&mut self, name: &str) {
        self.syntax.quote_ident(name, &mut self.sql);
    }
}
