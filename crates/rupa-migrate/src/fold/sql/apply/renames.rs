//! New names of constraints and indexes: a key and its index share theirs.

use crate::Engine;
use crate::fold::names::{Name, Space};
use crate::fold::sql::change::NOT_NULL;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};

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
                .any(|own| own.key.name.as_deref() == Some(name))
    }

    /// Forgets the constraint `name` of the table `at`, which may be gone and
    /// has a namesake now: on MySQL the foreign key, as the other kinds have
    /// names of their own.
    pub(super) fn forget_constraint(&mut self, at: usize, name: &str) {
        let engine = self.engine;
        let table = &mut self.tables[at];

        table
            .constraints
            .retain(|own| engine == Engine::MySql || !own.is(engine, name));
        table.foreign_keys.retain(|own| !own.is(engine, name));
        self.unbury(Scope::Table(at), Name::member(Space::Constraint, name));
    }

    /// Takes `name` for a constraint of the table `at`: refused while a
    /// certain step's has it, and any other that has it is forgotten.
    pub(super) fn claim_constraint(
        &mut self,
        at: usize,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        self.fresh(
            self.constraint_made(at, name, None),
            Scope::Table(at),
            Name::member(Space::Constraint, name),
        )?;
        self.forget_constraint(at, name);

        Ok(())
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

        self.claim_constraint(at, to)?;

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
            if own.key.name.as_deref() == Some(from) {
                own.key.name = Some(to.to_owned());
                found = true;
            }
        }

        let member = Name::member(Space::Constraint, from);

        if self.resolve(found.then_some(()), scope, member)?.is_none() {
            self.bury(scope, Name::member(Space::Constraint, to), None);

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
            if index.is(engine, from) {
                to.clone_into(&mut index.index.name);
            }
        }

        self.unbury(Scope::Database, name(to));
        self.bury(Scope::Database, name(from), self.end(by, Some(to)));
    }

    /// Whether `name` is an index or a key with one. On MySQL no name alone is,
    /// as each table has its own.
    pub(super) fn is_index(&self, name: Name<'_>) -> bool {
        self.indexed_table(name).is_some()
    }

    fn indexed_table(&self, name: Name<'_>) -> Option<usize> {
        self.tables.iter().position(|table| {
            self.engine != Engine::MySql
                && table.schema.as_deref() == name.schema
                && self.index_taken(table, name.name)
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
        self.fresh(
            self.index_made(Scope::Indexes(""), Name { name: to, ..name }, &[]),
            Scope::Indexes(""),
            Name { name: to, ..name },
        )?;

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
