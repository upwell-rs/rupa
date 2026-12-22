//! Indexes that SQL creates, renames and drops.

use super::keys::labels;
use crate::fold::index::{IndexState, Source};
use crate::fold::names::{self, Name, Qualified, Space};
use crate::fold::sql::change::{Aside, Drop, NewIndex, NewName, Rename};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{DatabaseIndex, DatabaseIndexPart, Engine};

impl<M: Clone> Context<M> {
    pub(super) fn sql_index(&mut self, by: &M, new: &NewIndex) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(new.table.table());

        if self.is_aside(table) {
            self.index_aside(table, new);

            return Ok(());
        }

        let Some(at) = self.table(table)? else {
            if let Some(name) = &new.name
                && let Some((scope, name)) = self.index_scope(table, None, name)
            {
                self.touch(name);
                self.bury(scope, name, None);
            }

            return Ok(());
        };
        let given = new.name.is_some();
        let named = match &new.name {
            Some(name) => name.clone(),
            None => self.index_label(at, new),
        };
        let columns: Vec<&str> = new
            .parts
            .iter()
            .map_while(|part| match &part.part {
                DatabaseIndexPart::Column(column) => Some(column.as_str()),
                _ => None,
            })
            .collect();
        let Some((scope, name)) = self.index_scope(table, Some(at), &named) else {
            return Ok(());
        };

        self.touch(name);

        if new.if_not_exists && self.is_index(name) {
            return Ok(());
        }

        self.fresh(self.index_made(scope, name, &columns), scope, name)?;

        for part in &new.parts {
            if let DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } =
                &part.part
            {
                self.column(at, column)?;
            }
        }

        for column in &new.included {
            self.column(at, column)?;
        }

        self.forget_index(scope, name);
        self.unbury(scope, name);

        let mut made = self.named(by, at, given);

        if new.if_not_exists && self.mode == Mode::Check {
            made.doubt();
        }

        self.tables[at].indexes.push(IndexState {
            made,
            index: DatabaseIndex {
                unique: new.unique,
                predicate: new.predicate.clone(),
                ..DatabaseIndex::new(
                    named.clone(),
                    new.parts.iter().map(|part| part.part.clone()).collect(),
                )
            },
            source: Source::Read {
                included: new.included.clone(),
            },
        });
        self.retire_implicit(at);

        Ok(())
    }

    /// Keeps the name of an index on something the schema doesn't hold.
    fn index_aside(&mut self, table: Name<'_>, new: &NewIndex) {
        if let Some(name) = &new.name {
            self.reader
                .asides
                .add(Qualified::from(Name { name, ..table }), Aside::Relation);
        }
    }

    /// What the engine names the index `new` of the table `at`, which SQL
    /// leaves without a name.
    fn index_label(&self, at: usize, new: &NewIndex) -> String {
        let label = labels(&new.parts, &new.included);

        if self.engine != Engine::Postgres {
            return names::mysql_index(&label, |name| {
                self.has_index(&self.tables[at], name) || self.has_unique(&self.tables[at], name)
            });
        }

        names::postgres(&self.tables[at].name, Some(&label), "idx", |name| {
            self.relation_taken(at, name)
        })
    }

    pub(super) fn sql_drop_indexes(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        for name in &dropped.names {
            let table = self.canonical(name.table());
            let name = Name {
                space: Space::Index,
                ..table
            };
            let known = self.is_index(name);

            if !known && self.is_aside(table) {
                self.reader.asides.forget(self.engine, table);
            } else if !known && dropped.if_exists {
                self.touch(name);
            } else {
                self.drop_key(by, Scope::Indexes(""), name)?;
            }
        }

        Ok(())
    }

    pub(super) fn sql_rename_index(
        &mut self,
        by: &M,
        renamed: &Rename,
    ) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(renamed.name.table());
        let name = Name {
            space: Space::Index,
            ..table
        };
        let known = self.is_index(name);

        if !known && self.is_aside(table) {
            self.rename_aside(renamed);

            return Ok(());
        }

        if !known && renamed.if_exists {
            self.touch(name);

            return Ok(());
        }

        match &renamed.to {
            NewName::Name(to) => self.rename_index(by, name, to),
            NewName::Schema(_) => self.unreadable(),
        }
    }
}
