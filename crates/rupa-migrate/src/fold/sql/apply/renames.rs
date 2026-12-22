//! New names of constraints and indexes: a key and its index share theirs.

use crate::fold::names::{self, Name, Space};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};

/// What PostgreSQL calls a `NOT NULL` constraint without a name at its end.
pub(super) const NOT_NULL: &str = "not_null";

impl<M: Clone> Context<M> {
    /// Whether the table `at` has a constraint `name` that is known.
    pub(super) fn has_constraint(&self, at: usize, name: &str) -> bool {
        let table = &self.tables[at];

        table
            .constraints
            .iter()
            .any(|own| own.is(self.engine, name))
            || table
                .foreign_keys
                .iter()
                .any(|own| own.name.as_deref() == Some(name))
    }

    /// Renames the constraint `from` of the table `at`, and the index of a
    /// key.
    pub(super) fn rename_constraint(
        &mut self,
        by: &M,
        at: usize,
        from: &str,
        to: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let scope = Scope::Table(at);

        if !self.has_constraint(at, from) && from.contains(NOT_NULL) {
            return self.unreadable();
        }

        let table = &mut self.tables[at];
        let mut found = false;
        let mut indexed = false;

        for own in table
            .constraints
            .iter_mut()
            .filter(|own| own.is(engine, from))
        {
            own.name = Some(to.to_owned());
            found = true;
            indexed |= own.kind.is_indexed();
        }

        for own in &mut table.foreign_keys {
            if own.name.as_deref() == Some(from) {
                own.name = Some(to.to_owned());
                found = true;
            }
        }

        let member = Name::member(Space::Constraint, from);

        if self.resolve(found.then_some(()), scope, member)?.is_none() {
            return Ok(());
        }

        self.unbury(scope, Name::member(Space::Constraint, to));
        self.bury(scope, member, self.end(by, Some(to)));

        if indexed {
            self.renamed_index(by, at, from, to);
        }

        Ok(())
    }

    /// Records that the index `from` of the table `at` is `to` now.
    fn renamed_index(&mut self, by: &M, at: usize, from: &str, to: &str) {
        let engine = self.engine;
        let schema = self.tables[at].schema.clone();
        let name = |name| Name {
            space: Space::Index,
            schema: schema.as_deref(),
            name,
        };

        for index in &mut self.tables[at].indexes {
            if names::same(engine, Space::Index, &index.index.name, from) {
                to.clone_into(&mut index.index.name);
            }
        }

        self.unbury(Scope::Database, name(to));
        self.bury(Scope::Database, name(from), self.end(by, Some(to)));
    }

    /// Whether `name` is an index or a key with one.
    pub(super) fn is_index(&self, name: Name<'_>) -> bool {
        self.indexed_table(name).is_some()
    }

    fn indexed_table(&self, name: Name<'_>) -> Option<usize> {
        self.tables.iter().position(|table| {
            table.schema.as_deref() == name.schema
                && (self.has_index(table, name.name) || self.has_unique(table, name.name))
        })
    }

    /// Renames an index, and the key it is of.
    pub(super) fn rename_index(
        &mut self,
        by: &M,
        name: Name<'_>,
        to: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let found = self.indexed_table(name);

        self.touch(name);

        let Some(at) = self.resolve(found, Scope::Indexes(""), name)? else {
            self.bury(Scope::Database, Name { name: to, ..name }, None);

            return Ok(());
        };
        let key = self.tables[at]
            .constraints
            .iter()
            .any(|own| own.is_index(engine, name.name));

        if key {
            self.rename_constraint(by, at, name.name, to)
        } else {
            self.renamed_index(by, at, name.name, to);

            Ok(())
        }
    }
}
