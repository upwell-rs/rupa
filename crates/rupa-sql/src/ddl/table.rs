//! `CREATE TABLE` and the checks on its keys: identity, foreign keys and keyable columns.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ForeignKey, ReferentialAction, Table};
use rupa_core::{DialectId, Generated};

use super::column::KeyForm;
use super::render::Ddl;
use super::{SchemaError, types};
use crate::RenderError;

impl Ddl<'_> {
    pub(super) fn create_table(&mut self, table: &Table) -> Result<(), RenderError> {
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
    pub(super) fn keyable(
        &self,
        table: &Table,
        columns: &[&'static str],
    ) -> Result<(), SchemaError> {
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

    pub(super) fn unindexable(&self, column: &ColumnDef) -> SchemaError {
        SchemaError::Unindexable {
            column: column.name,
            ty: column.ty,
            dialect: self.dialect,
        }
    }

    pub(super) fn find<'t>(
        &self,
        table: &'t Table,
        name: &'static str,
    ) -> Result<&'t ColumnDef, SchemaError> {
        table
            .columns
            .iter()
            .find(|c| c.name == name)
            .ok_or(SchemaError::UnknownColumn {
                table: table.table.name,
                column: name,
            })
    }
}
