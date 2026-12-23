//! Indexes that SQL creates, renames and drops.

use super::keys::labels;
use crate::fold::generated::NamedBy;
use crate::fold::index::expressions;
use crate::fold::index::{IndexState, Source};
use crate::fold::names::{self, Name, Space};
use crate::fold::sql::change::{Drop, NewIndex, NewName, Rename};
use crate::fold::sql::objects::Kind;
use crate::fold::state::Scope;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode, sqlite};
use crate::{DatabaseIndex, DatabaseIndexPart, Engine};

impl<M: Clone> Context<M> {
    pub(super) fn sql_index(&mut self, by: &M, new: &NewIndex) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(new.table.table());

        if self.is_aside(new.table.table()) {
            let beside = self.kept(new.table.table());
            let given = new.name.as_deref().filter(|_| new.if_not_exists);
            let taken = given.is_some_and(|name| self.relation_taken(beside, name));

            if !taken {
                self.index_aside(
                    by,
                    new.table.table(),
                    new.name.as_deref(),
                    &labels(&new.parts, &new.included),
                );
            }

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
        let given = NamedBy::of(new.name.as_deref());
        let named = match &new.name {
            Some(name) => name.clone(),
            None => self.index_label(at, new),
        };
        let columns: Vec<&str> = new
            .parts
            .iter()
            .map_while(|part| part.part.column())
            .collect();
        let Some((scope, name)) = self.index_scope(table, Some(at), &named) else {
            return Ok(());
        };

        self.touch(name);

        if new.if_not_exists && (self.is_index(name) || self.is_passed_over(table, name.name)?) {
            return Ok(());
        }

        self.fresh(self.index_made(scope, name, &columns), scope, name)?;

        let parts = self.sql_parts(at, new)?;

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
                ..DatabaseIndex::new(named, parts)
            },
            source: Source::Read {
                included: new.included.clone(),
                unserving: Vec::new(),
            },
        });
        self.retire_implicit(at);

        Ok(())
    }

    /// The parts of the index `new` of the table `at`, after checking the
    /// columns they name. SQLite takes a name in quotes for a string if no
    /// column has it, and writes it as one at some later change. So that is
    /// refused when a schema is built, but not when checking. As it may be a
    /// secret, the refusal doesn't tell the name.
    fn sql_parts(
        &mut self,
        at: usize,
        new: &NewIndex,
    ) -> Result<Vec<DatabaseIndexPart>, FoldErrorKind<M>> {
        let mut parts = Vec::with_capacity(new.parts.len());

        for new in &new.parts {
            let mut part = new.part.clone();

            if let DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } =
                &mut part
            {
                if self.engine != Engine::Sqlite {
                    self.column(at, column)?;
                } else if let Some(found) = self.find_column(at, column) {
                    column.clone_from(&self.tables[at].columns[found].column.name);
                } else if self.mode == Mode::Fold && new.may_be_text {
                    self.unreadable()?;
                } else if self.mode == Mode::Fold {
                    self.column(at, column)?;
                }
            }

            parts.push(part);
        }

        if self.engine == Engine::Sqlite && self.mode == Mode::Fold {
            for text in expressions(&parts, new.predicate.as_deref()) {
                for column in sqlite::quoted(text) {
                    if self.find_column(at, &column).is_none() {
                        self.unreadable()?;
                    }
                }
            }
        }

        Ok(parts)
    }

    /// What the engine names the index `new` of the table `at`, which SQL
    /// leaves without a name.
    fn index_label(&self, at: usize, new: &NewIndex) -> String {
        let label = labels(&new.parts, &new.included);

        if self.engine != Engine::Postgres {
            return names::mysql_index(&label, |name| self.index_taken(&self.tables[at], name));
        }

        names::postgres(&self.tables[at].name, Some(&label), "idx", |name| {
            self.relation_taken(self.tables[at].name(), name)
        })
    }

    pub(super) fn sql_drop_indexes(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        for dropping in &dropped.names {
            let name = Name {
                space: Space::Index,
                ..self.canonical(dropping.table())
            };

            if self.is_aside(dropping.table()) {
                self.drop_aside(dropping.table());
            } else if !self.is_index(name) && dropped.if_exists {
                self.touch(name);
            } else {
                if dropped.drops == Drops::Cascade
                    && let Some((at, columns)) = self.referable(name)
                {
                    self.release(at, &columns)?;
                }

                self.drop_key(by, Scope::Indexes(""), name)?;
            }
        }

        Ok(())
    }

    /// The table of the index `name` and its columns, if a foreign key can
    /// reference them for it.
    fn referable(&self, name: Name<'_>) -> Option<(usize, Vec<String>)> {
        self.tables
            .iter()
            .enumerate()
            .filter(|(_, table)| table.schema.as_deref() == name.schema)
            .find_map(|(at, table)| {
                let index = table
                    .indexes
                    .iter()
                    .find(|own| own.is(self.engine, name.name))?;
                let columns = index.referable()?.into_iter().map(str::to_owned);

                Some((at, columns.collect()))
            })
    }

    pub(super) fn sql_rename_index(
        &mut self,
        by: &M,
        renamed: &Rename,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = Name {
            space: Space::Index,
            ..self.canonical(renamed.name.table())
        };

        if self.is_aside(renamed.name.table()) {
            let name = renamed.name.table();

            if renamed.if_exists && self.is_missing(name) {
                return Ok(());
            }

            return self.rename_relation(by, name, Kind::Index, &renamed.to, renamed.if_exists);
        }

        if !self.is_index(name) && renamed.if_exists {
            self.touch(name);
            self.may_be_made(self.renamed(name, &renamed.to));

            return Ok(());
        }

        let skips = self.may_skip(renamed.if_exists, name);
        let taken = match &renamed.to {
            NewName::Name(to) => self.rename_index(by, name, to),
            NewName::Schema(_) => self.unreadable(),
        };

        if skips { Ok(()) } else { taken }
    }
}
