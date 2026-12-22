//! The names new relations take: which are in use, and what a relation that
//! has one now takes it from.

use crate::Engine;
use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::{TableState, TypeState};
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    /// Whether `IF NOT EXISTS` passes over a new relation `name` in the schema
    /// of `beside`, since another has its name. A view may have gone along with
    /// something else, so what one passes over can't be read. When checking
    /// any other may be gone too, so that nothing is passed over for it.
    pub(super) fn is_passed_over(
        &mut self,
        beside: Name<'_>,
        name: &str,
    ) -> Result<bool, FoldErrorKind<M>> {
        if self.is_beside(Name { name, ..beside }) {
            return self.unreadable().map(|()| true);
        }

        Ok(self.engine == Engine::Postgres
            && self.mode == Mode::Fold
            && self.relation_taken(beside, name))
    }

    /// Keeps the relation `created`, unless a table certainly has its name:
    /// then the database made none.
    pub(super) fn create_aside(&mut self, created: &Qualified) {
        let name = self.canonical(created.table());

        self.unbury(Scope::Database, name);
        self.give_up(name);

        if !self.relation_taken(name, name.name) {
            self.reader.asides.add(name.into(), None);
        }
    }

    /// Forgets the table, the composite type and the index `name` where they
    /// aren't certain, since a relation that isn't one of them has the name
    /// now. When checking, that may be one with a schema or without one. A
    /// temporary relation only hides them.
    pub(super) fn give_up(&mut self, name: Name<'_>) {
        if name.schema == Some(TEMPORARY) {
            return;
        }

        let known = self
            .tables
            .iter()
            .map(TableState::name)
            .chain(self.types.iter().map(TypeState::name))
            .map(|own| Name {
                schema: own.schema,
                ..name
            })
            .filter(|&own| self.is_itself(name, own));
        let mut written: Vec<Qualified> = Vec::new();

        for own in known.map(Qualified::from) {
            if !written.contains(&own) {
                written.push(own);
            }
        }

        for own in &written {
            self.give_up_exact(own);
        }
    }

    /// Forgets what isn't certain and is written `name`.
    fn give_up_exact(&mut self, name: &Qualified) {
        let scope = Scope::Indexes("");
        let index = Name {
            space: Space::Index,
            ..name.table()
        };
        let epoch = self.epoch;

        if let Some(at) = self.find_table(name.table())
            && !self.tables[at].made.certain(epoch)
        {
            self.tables.remove(at);
            self.bury(Scope::Database, name.table(), None);
        }

        if let Some(at) = self.find_type(name.ty())
            && self.types[at].is_composite()
            && !self.types[at].made.certain(epoch)
        {
            self.types.remove(at);
            self.bury(Scope::Database, name.ty(), None);
        }

        if self.engine != Engine::MySql
            && self
                .index_made(scope, index, &[])
                .is_some_and(|made| !made.certain(epoch))
        {
            self.forget_index(scope, index);
            self.bury(scope, index, None);
        }
    }
}
