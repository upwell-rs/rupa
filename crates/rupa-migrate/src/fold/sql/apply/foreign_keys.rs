//! Foreign keys that SQL adds.

use crate::DatabaseForeignKey;
use crate::fold::generated::borrowed;
use crate::fold::names::{Name, Space};
use crate::fold::sql::change::{NewKey, References, Rule};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};

impl<M: Clone> Context<M> {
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

        let columns = match self.find_table(table) {
            Some(own) if references.columns.is_empty() => self.tables[own].primary_key().to_vec(),
            _ => references.columns.clone(),
        };

        if let Some(name) = &key.name {
            self.fresh(
                self.constraint_made(at, name, None),
                Scope::Table(at),
                Name::member(Space::Constraint, name),
            )?;
            self.forget_constraint(at, name);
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
