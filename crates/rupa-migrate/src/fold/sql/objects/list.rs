//! Everything with a name that lives, and what is gone.

use super::key::{Argument, Key, Kind, Match};
use super::links::Links;
use crate::fold::Mode;
use crate::fold::graves::End;
use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::Made;
use crate::fold::sql::lifetime::TEMPORARY;
use crate::fold::sql::postgres;
use crate::fold::sql::schedule::Schedule;
use crate::{DatabaseObject, Engine, ObjectKind};

/// Something with a name, and the migration that made it.
#[derive(Debug, Clone)]
pub(in crate::fold::sql) struct Object<M> {
    pub(in crate::fold::sql) made: Made<M>,
    pub(in crate::fold::sql) key: Key,
    pub(in crate::fold::sql) links: Links,
    /// When an event runs.
    pub(in crate::fold::sql) schedule: Schedule,
}

/// What has a name beside tables and types.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Objects<M> {
    pub(in crate::fold::sql) living: Vec<Object<M>>,
    /// What is gone, apart from relations, whose names are those of tables.
    pub(in crate::fold::sql) gone: Vec<Gone<M>>,
    /// Whether a script made an extension, which brings what no statement
    /// names.
    pub(in crate::fold::sql) extended: bool,
}

/// A name nothing is known to hold.
#[derive(Debug, Clone)]
pub(in crate::fold::sql) struct Gone<M> {
    pub(in crate::fold::sql) key: Key,
    /// How it went; `None` for a name that something may hold after all.
    pub(in crate::fold::sql) end: Option<End<M>>,
}

impl<M> Object<M> {
    pub(in crate::fold::sql) fn new(made: Made<M>, key: Key, links: Links) -> Self {
        Self {
            made,
            key,
            links,
            schedule: Schedule::default(),
        }
    }

    /// Whether it is the relation `name` or an index of it.
    fn belongs(&self, engine: Engine, name: Name<'_>) -> bool {
        let of = self
            .key
            .on
            .as_ref()
            .filter(|_| self.key.kind == Kind::Index);

        self.key.kind.is_relation()
            && (self.key.name.table().is(engine, name)
                || of.is_some_and(|of| of.table().is(engine, name)))
    }

    /// Whether it is a trigger on the table or view `name`.
    pub(in crate::fold::sql) fn is_trigger_on(&self, engine: Engine, name: Name<'_>) -> bool {
        self.key.is(ObjectKind::Trigger)
            && self
                .key
                .on
                .as_ref()
                .is_some_and(|on| on.table().is(engine, name))
    }
}

impl<M> Objects<M> {
    pub(in crate::fold::sql) const fn new() -> Self {
        Self {
            living: Vec::new(),
            gone: Vec::new(),
            extended: false,
        }
    }

    /// The names of the relations, and of the indexes on them.
    pub(in crate::fold::sql) fn relations(&self) -> impl Iterator<Item = Name<'_>> {
        self.living
            .iter()
            .filter(|own| own.key.kind.is_relation())
            .map(|own| own.key.name.table())
    }

    /// The relation `name`, or the index of one.
    pub(in crate::fold::sql) fn relation(
        &self,
        engine: Engine,
        name: Name<'_>,
    ) -> Option<&Object<M>> {
        self.living
            .iter()
            .find(|own| own.key.kind.is_relation() && own.key.name.table().is(engine, name))
    }

    /// The names of the routines.
    pub(in crate::fold::sql) fn routines(&self) -> impl Iterator<Item = &str> {
        self.living
            .iter()
            .filter(|own| own.key.kind.is_routine())
            .map(|own| own.key.name.name.as_str())
    }

    /// Whether a call by the name of the routine `key` may be of another: one
    /// that shares it, or one of PostgreSQL's own.
    pub(in crate::fold::sql) fn is_overloaded(&self, key: &Key) -> bool {
        let own = key.name.schema.is_none() && postgres::is_known_call(&key.name.name);

        own || self
            .living
            .iter()
            .any(|own| own.key.kind.is_routine() && own.key.name == key.name && own.key != *key)
    }

    /// Follows the routine `old` to the name `new` wherever another names it.
    /// What may name it under another spelling is no longer certain.
    pub(in crate::fold::sql) fn renamed_routine(
        &mut self,
        engine: Engine,
        mode: Mode,
        old: &Key,
        new: &Key,
    ) {
        let overloaded = self.is_overloaded(old);
        let near = |own: &Qualified| {
            mode == Mode::Check && *own != old.name && own.table().may_be(engine, old.name.table())
        };

        for own in &mut self.living {
            let named = own.links.calls.iter().chain(&own.links.executes);

            if named.into_iter().any(near) {
                own.made.doubt();
            }

            own.links.renamed_routine(old, new, overloaded);
        }
    }

    /// The position of what `key` names.
    pub(in crate::fold::sql) fn find(
        &self,
        engine: Engine,
        mode: Mode,
        key: &Key,
    ) -> Option<usize> {
        self.living
            .iter()
            .position(|own| key.fits(&own.key) && own.key.compare(engine, mode, key) == Match::Same)
    }

    /// Forgets the relation `name` and its indexes.
    pub(in crate::fold::sql) fn forget(&mut self, engine: Engine, name: Name<'_>) {
        self.living.retain(|own| !own.belongs(engine, name));
    }

    /// Gives the relation `name` the name `to`. Its indexes move with it to
    /// another schema.
    pub(in crate::fold::sql) fn rename(&mut self, engine: Engine, name: Name<'_>, to: &Qualified) {
        for own in self
            .living
            .iter_mut()
            .filter(|own| own.belongs(engine, name))
        {
            if own.key.name.table().is(engine, name) {
                own.key.name.name.clone_from(&to.name);
            } else {
                own.key.on = Some(to.clone());
            }

            own.key.name.schema.clone_from(&to.schema);
        }
    }

    /// Follows what is called `from` to the name `to` wherever another names
    /// it. What may name it under another spelling is no longer certain.
    pub(in crate::fold) fn renamed(
        &mut self,
        engine: Engine,
        mode: Mode,
        from: Name<'_>,
        to: Name<'_>,
    ) {
        for own in &mut self.living {
            let trigger = own.key.is(ObjectKind::Trigger);
            let on = own
                .key
                .on
                .as_mut()
                .filter(|_| trigger && from.space == Space::Table);
            let arguments = own
                .key
                .arguments
                .iter_mut()
                .flat_map(|taken| taken.each_mut())
                .filter(|_| matches!(from.space, Space::Table | Space::Type))
                .filter_map(Argument::ty_mut);
            let mut moved = false;
            let mut doubted = false;

            for name in own.links.names_mut(from.space).chain(arguments).chain(on) {
                let written = Name {
                    space: from.space,
                    ..name.table()
                };

                if written.is(engine, from) {
                    *name = to.into();
                    moved = true;
                } else {
                    doubted |= mode == Mode::Check && written.may_be(engine, from);
                }
            }

            if doubted {
                own.made.doubt();
            }

            if moved && trigger && engine == Engine::Postgres && from.space == Space::Table {
                let schema = own.key.on.as_ref().and_then(|on| on.schema.clone());

                own.key.name.schema = schema;
            }
        }
    }

    /// Follows the column `from` of the table `table` to the name `to`. A word
    /// may be of another column, so it can be either from now on.
    pub(in crate::fold) fn renamed_column(&mut self, table: Name<'_>, from: &str, to: &str) {
        let is_of =
            |own: &Qualified| own.schema.as_deref() == table.schema && own.name == table.name;

        for own in &mut self.living {
            let columns = own.links.columns.iter_mut();

            for column in columns.filter(|own| is_of(&own.table) && own.name == from) {
                to.clone_into(&mut column.name);
            }

            if own.links.words.iter().any(|word| word == from) {
                own.links.words.push(to.to_owned());
            }
        }
    }

    /// Records how what `key` names went, in place of what was known of it.
    pub(in crate::fold::sql) fn bury(
        &mut self,
        engine: Engine,
        mode: Mode,
        key: Key,
        end: Option<End<M>>,
    ) {
        self.gone
            .retain(|own| own.key.compare(engine, mode, &key) != Match::Same);
        self.gone.push(Gone { key, end });
    }

    /// Forgets that `key` was gone, since it exists again, and that everything
    /// of its name was.
    pub(in crate::fold::sql) fn unbury(&mut self, engine: Engine, mode: Mode, key: &Key) {
        self.gone.retain(|own| {
            own.key.compare(engine, mode, key) != Match::Same
                && !(own.key.arguments.is_none()
                    && own.key.alike(engine, mode, key) == Match::Same
                    && key.arguments.is_some())
        });
    }

    /// Makes what may be what `key` names under another spelling uncertain,
    /// and says whether there was any. A routine named without its arguments
    /// is the one of that name.
    pub(in crate::fold::sql) fn doubt_near(
        &mut self,
        engine: Engine,
        mode: Mode,
        key: &Key,
    ) -> bool {
        let near = |own: &Key| match key.arguments {
            None => own.alike(engine, mode, key) == Match::Near,
            Some(_) => own.compare(engine, mode, key) == Match::Near,
        };
        let mut found = false;

        for own in self.living.iter_mut().filter(|own| near(&own.key)) {
            own.made.doubt();
            found = true;
        }

        for own in self.gone.iter_mut().filter(|own| near(&own.key)) {
            own.end = None;
            found = true;
        }

        found
    }

    /// Whether a temporary relation or trigger that is left may hide one of
    /// these or the table of a trigger, by the names `hidden` picks.
    pub(in crate::fold::sql) fn may_hide(&self, hidden: impl Fn(&str) -> bool) -> bool {
        self.living
            .iter()
            .filter(|own| own.key.kind.is_relation() || own.key.is(ObjectKind::Trigger))
            .any(|own| {
                let on = own.key.on.as_ref().map(|on| on.name.as_str());

                hidden(&own.key.name.name) || on.is_some_and(&hidden)
            })
    }

    /// Takes the names of the temporary relations and triggers that are left.
    pub(in crate::fold::sql) fn end(&mut self) -> Vec<String> {
        let ended = self
            .living
            .extract_if(.., |own| own.key.is_temporary())
            .map(|own| own.key.name.name)
            .collect();

        self.living.retain(|own| {
            own.key
                .on
                .as_ref()
                .is_none_or(|on| on.schema.as_deref() != Some(TEMPORARY))
        });

        ended
    }

    /// What a schema lists, in order. An event that goes by itself may be gone.
    pub(in crate::fold) fn listed(&self) -> Vec<DatabaseObject> {
        let mut listed: Vec<_> = self
            .living
            .iter()
            .filter(|own| !own.schedule.goes())
            .filter_map(|own| own.key.listed())
            .collect();

        listed.sort_unstable();

        listed
    }
}
