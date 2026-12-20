//! Renders [`rupa_core::schema`] operations to one DDL script each.
//!
//! What a dialect cannot express is a [`SchemaError`], never a silent
//! rewrite: SQLite cannot add a `NOT NULL` column without a default, MySQL
//! cannot key unbounded text, and identity columns follow each dialect's
//! rules. Operations that need a table rebuild on SQLite are not offered:
//! constraints are created with their table there, never added or dropped.
//!
//! Checks that need column types or names are made where the operation
//! carries them: `CREATE TABLE`, `ADD COLUMN` and `CREATE INDEX`, whose
//! columns and kind are typed. Expressions (index parts and predicates) are
//! written in DDL mode: no bound parameters, checked literals, and only what
//! a schema object may hold ([`ExprRefusal`]). A foreign key into an existing
//! table names columns without types, so an unknown column is rejected by the
//! server.
//!
//! An operation is one statement, except where PostgreSQL stores a comment:
//! it has no comment clause, so a `COMMENT ON` statement follows the one that
//! creates the commented table or column. SQLite stores no comments, so an
//! operation that only changes one renders as an SQL comment there.

mod column;
mod comment;
mod constraint;
mod error;
mod expr;
mod index;
pub(crate) mod literal;
mod types;

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ForeignKey, ReferentialAction, SchemaOp, Table};
use rupa_core::{Dialect, DialectId, Generated};

use column::KeyForm;

pub use error::{ConstraintChange, ExprRefusal, IndexRefusal, SchemaError};

use crate::writer::Syntax;
use crate::{RenderError, syntax_for};

/// Renders `op` for `dialect` as one script, without a trailing `;`.
///
/// The script is one statement, except for PostgreSQL, where `; COMMENT ON ..`
/// follows a `CREATE TABLE` or `ADD COLUMN` for each comment, and for a
/// comment-only operation on SQLite, which is an SQL comment that runs
/// nothing. Run it as a script, never as a single prepared statement.
pub fn render_schema(op: &SchemaOp, dialect: &dyn Dialect) -> Result<String, RenderError> {
    let mut ddl = Ddl {
        target: dialect,
        dialect: dialect.id(),
        syntax: syntax_for(dialect)?,
        sql: String::new(),
    };

    ddl.op(op)?;

    Ok(ddl.sql)
}

/// One script being written.
struct Ddl<'a> {
    target: &'a dyn Dialect,
    dialect: DialectId,
    syntax: &'static dyn Syntax,
    sql: String,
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
        }

        Ok(())
    }

    fn create_table(&mut self, table: &Table) -> Result<(), RenderError> {
        let name = table.table.name;
        let identity = self.identity(table)?;
        let sqlite_identity = self.dialect == DialectId::Sqlite && identity.is_some();

        if table.columns.is_empty() {
            return Err(SchemaError::NoColumns(name).into());
        }

        for column in table
            .primary_key
            .iter()
            .chain(table.foreign_keys.iter().flat_map(|f| &f.columns))
        {
            self.find(table, column)?;
        }

        self.length_checked_keys(table)?;

        self.sql.push_str("CREATE TABLE ");
        self.table(table.table);
        self.sql.push_str(" (");

        for (i, column) in table.columns.iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            let form = if sqlite_identity && identity == Some(column.name) {
                KeyForm::SqliteRowid
            } else {
                KeyForm::Plain
            };

            self.column(table.table, column, form)?;
        }

        if !table.primary_key.is_empty() && !sqlite_identity {
            self.keyable(table, &table.primary_key)?;
            self.sql.push_str(", PRIMARY KEY (");
            self.idents(&table.primary_key);
            self.sql.push(')');
        }

        for foreign_key in &table.foreign_keys {
            self.foreign_key(&table.table, foreign_key)?;
        }

        self.table_constraints(table)?;

        self.sql.push(')');
        self.comments(table.table, table.comment, &table.columns)?;

        Ok(())
    }

    /// The table's identity column, checked against the dialect's rules.
    fn identity(&self, table: &Table) -> Result<Option<&'static str>, SchemaError> {
        let mut identities = table
            .columns
            .iter()
            .filter(|c| c.generated == Some(Generated::Identity));
        let Some(identity) = identities.next() else {
            return Ok(None);
        };

        if identities.next().is_some() {
            return Err(SchemaError::SeveralIdentities(table.table.name));
        }

        if self.dialect != DialectId::Postgres && table.primary_key != [identity.name] {
            return Err(SchemaError::IdentityKey(identity.name));
        }

        Ok(Some(identity.name))
    }

    fn foreign_key(
        &mut self,
        table: &TableRef,
        foreign_key: &ForeignKey,
    ) -> Result<(), SchemaError> {
        let references = foreign_key.references;

        if foreign_key.columns.len() != references.columns.len() || references.columns.is_empty() {
            return Err(SchemaError::ForeignKeyArity(table.name));
        }

        self.sql.push_str(", FOREIGN KEY (");
        self.idents(&foreign_key.columns);
        self.sql.push_str(") REFERENCES ");

        if self.dialect == DialectId::Sqlite {
            if references.table.schema.is_some() && references.table.schema != table.schema {
                return Err(SchemaError::CrossSchemaReference(table.name));
            }

            self.ident(references.table.name);
        } else {
            self.table(references.table);
        }

        self.sql.push_str(" (");
        self.idents(references.columns);
        self.sql.push(')');
        self.sql.push_str(match foreign_key.on_delete {
            ReferentialAction::NoAction => "",
            ReferentialAction::Restrict => " ON DELETE RESTRICT",
            ReferentialAction::Cascade => " ON DELETE CASCADE",
            ReferentialAction::SetNull => " ON DELETE SET NULL",
        });

        Ok(())
    }

    /// MySQL cannot key unbounded types.
    fn keyable(&self, table: &Table, columns: &[&'static str]) -> Result<(), SchemaError> {
        if self.dialect != DialectId::MySql {
            return Ok(());
        }

        for name in columns {
            let column = self.find(table, name)?;

            if types::mysql_unbounded(column.ty) {
                return Err(self.unindexable(column));
            }
        }

        Ok(())
    }

    fn unindexable(&self, column: &ColumnDef) -> SchemaError {
        SchemaError::Unindexable {
            column: column.name,
            ty: column.ty,
            dialect: self.dialect,
        }
    }

    fn find<'t>(&self, table: &'t Table, name: &'static str) -> Result<&'t ColumnDef, SchemaError> {
        table
            .columns
            .iter()
            .find(|c| c.name == name)
            .ok_or(SchemaError::UnknownColumn {
                table: table.table.name,
                column: name,
            })
    }

    fn alter(&mut self, table: TableRef) {
        self.sql.push_str("ALTER TABLE ");
        self.table(table);
    }

    fn table(&mut self, table: TableRef) {
        if let Some(schema) = table.schema {
            self.ident(schema);
            self.sql.push('.');
        }

        self.ident(table.name);
    }

    fn idents(&mut self, names: &[&'static str]) {
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            self.ident(name);
        }
    }

    fn ident(&mut self, name: &str) {
        self.syntax.quote_ident(name, &mut self.sql);
    }
}

#[cfg(test)]
mod tests;
