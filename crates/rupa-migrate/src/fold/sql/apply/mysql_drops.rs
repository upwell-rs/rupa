//! Dropping MySQL's keys, indexes and checks, and renaming its indexes.

use super::mysql_keys::PRIMARY;
use super::restated::in_order;
use crate::fold::index::Source;
use crate::fold::names::{Name, Space};
use crate::fold::parts::KeyKind;
use crate::fold::sql::whole::DroppedKey;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};

impl<M: Clone> Context<M> {
    /// Drops the key `dropped` of the table `at`, which is named `table`.
    pub(super) fn mysql_drop_key(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        dropped: &DroppedKey,
    ) -> Result<(), FoldErrorKind<M>> {
        let state = &self.tables[at];
        let is_check = |name: &str| {
            state
                .constraints
                .iter()
                .any(|own| own.kind == KeyKind::Check && own.is(self.engine, name))
        };
        let is_foreign = |name: &str| {
            state
                .foreign_keys
                .iter()
                .any(|own| own.is(self.engine, name))
        };

        match dropped {
            DroppedKey::Primary => self.drop_primary(at),
            DroppedKey::Index(name) | DroppedKey::Constraint(name)
                if name.eq_ignore_ascii_case(PRIMARY) =>
            {
                self.drop_primary(at)
            }
            DroppedKey::Check(name) => self.drop_constraint(by, table, name, KeyKind::Check),
            DroppedKey::Constraint(name) if is_check(name) => {
                self.drop_constraint(by, table, name, KeyKind::Check)
            }
            DroppedKey::Constraint(name) if is_foreign(name) || !self.index_taken(state, name) => {
                self.drop_foreign_key(by, at, name)
            }
            DroppedKey::Foreign(name) => self.drop_foreign_key(by, at, name),
            DroppedKey::Index(name) | DroppedKey::Constraint(name) => {
                self.drop_key(by, Scope::Table(at), Name::member(Space::Index, name))
            }
        }
    }

    /// Drops the primary key of the table `at`, whose columns still refuse
    /// `NULL`.
    fn drop_primary(&mut self, at: usize) -> Result<(), FoldErrorKind<M>> {
        let constraints = &mut self.tables[at].constraints;
        let before = constraints.len();

        constraints.retain(|own| own.kind != KeyKind::Primary);

        let dropped = constraints.len() < before;

        self.resolve(
            dropped.then_some(()),
            Scope::Table(at),
            Name::member(Space::Constraint, PRIMARY),
        )
        .map(drop)
    }

    fn drop_foreign_key(&mut self, by: &M, at: usize, name: &str) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let keys = &mut self.tables[at].foreign_keys;
        let before = keys.len();
        let member = Name::member(Space::Constraint, name);

        keys.retain(|own| !own.is(engine, name));

        let dropped = keys.len() < before;

        if self
            .resolve(dropped.then_some(()), Scope::Table(at), member)?
            .is_some()
        {
            self.bury(Scope::Table(at), member, self.end(by, None));
        }

        Ok(())
    }

    /// Gives the indexes of the table `at` new names, all at once. One MySQL
    /// made for a foreign key is an index like any other then.
    pub(super) fn mysql_rename_indexes(
        &mut self,
        by: &M,
        at: usize,
        renames: &[(String, String)],
    ) -> Result<(), FoldErrorKind<M>> {
        let renames = renames
            .iter()
            .map(|(from, to)| (from.as_str(), to.as_str()))
            .collect();
        let Some(renames) = in_order(renames, |a, b| self.same(Space::Index, a, b)) else {
            return self.unreadable();
        };

        for (from, to) in renames {
            self.mysql_rename_index(by, at, &from, &to)?;
        }

        Ok(())
    }

    fn mysql_rename_index(
        &mut self,
        by: &M,
        at: usize,
        from: &str,
        to: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let scope = Scope::Table(at);
        let target = Name::member(Space::Index, to);

        if !self.same(Space::Index, from, to) {
            self.fresh(self.index_made(scope, target, &[]), scope, target)?;
            self.forget_index(scope, target);
        }

        let table = &mut self.tables[at];
        let mut found = false;

        for own in table.indexes.iter_mut().filter(|own| own.is(engine, from)) {
            to.clone_into(&mut own.index.name);
            found = true;

            if own.source.is_implicit() {
                own.source = Source::Read {
                    included: Vec::new(),
                    unserving: Vec::new(),
                };
            }
        }

        for own in table
            .constraints
            .iter_mut()
            .filter(|own| own.is_index(engine, from))
        {
            own.name = Some(to.to_owned());
            found = true;
        }

        let member = Name::member(Space::Index, from);

        if self.resolve(found.then_some(()), scope, member)?.is_none() {
            self.bury(scope, target, None);

            return Ok(());
        }

        self.bury(scope, member, self.end(by, Some(to)));
        self.unbury(scope, target);

        Ok(())
    }
}
