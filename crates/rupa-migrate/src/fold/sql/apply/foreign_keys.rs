//! Foreign keys that SQL adds.

use crate::fold::generated::borrowed;
use crate::fold::names::Name;
use crate::fold::sql::change::{NewKey, References, Rule};
use crate::fold::{Context, FoldErrorKind};
use crate::{DatabaseForeignKey, Engine};

impl<M: Clone> Context<M> {
    /// Adds the foreign key `key`. One that names no columns is over the
    /// primary key of the table it references, which on SQLite may come later.
    pub(super) fn sql_foreign_key(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        references: &References,
    ) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(references.table.table());

        for column in &key.columns {
            self.column(at, column)?;
        }

        let unsaid = references.columns.is_empty() && self.engine != Engine::Sqlite;
        let columns = match self.find_table(table) {
            Some(own) if unsaid => self.tables[own].primary_key().to_vec(),
            _ => references.columns.clone(),
        };

        if let Some(name) = &key.name {
            self.claim_constraint(at, name)?;
        }

        self.foreign_key(
            by,
            at,
            DatabaseForeignKey {
                name: key.name.clone(),
                schema: table.schema.map(str::to_owned),
                on_delete: references.on_delete,
                on_update: references.on_update,
                ..DatabaseForeignKey::new(key.columns.clone(), table.name, columns)
            },
        );

        Ok(())
    }

    /// Checks that what the foreign keys of `keys` reference lives, apart from
    /// the table `creating` they are to be keys of.
    pub(super) fn sql_referenced(
        &mut self,
        keys: &[NewKey],
        creating: Option<Name<'_>>,
    ) -> Result<(), FoldErrorKind<M>> {
        for key in keys {
            if let Rule::Foreign(references) = &key.rule {
                let table = self.canonical(references.table.table());

                if !creating.is_some_and(|own| self.is_itself(own, table)) {
                    self.referenced(table, &borrowed(&references.columns))?;
                }
            }
        }

        Ok(())
    }
}
