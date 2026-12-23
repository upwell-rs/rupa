//! Creating what has a name and is neither a table nor a type.

use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::Made;
use crate::fold::sql::lifetime::{Lifetime, TEMPORARY};
use crate::fold::sql::named::{Existing, Named, NewObject};
use crate::fold::sql::objects::{Argument, Arguments, Key, Kind, Match, Object};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, Mode, SchemaObject};
use crate::{Engine, ObjectKind};

impl<M: Clone> Context<M> {
    /// What `named` names, by the name a new thing of it has.
    fn key(&mut self, named: &Named) -> Result<Key, FoldErrorKind<M>> {
        let mut key = Key::new(named.kind, named.name.clone());

        if self.engine == Engine::MySql
            && self.mode == Mode::Fold
            && key.name.schema.is_some()
            && !key.is_temporary()
        {
            self.unreadable()?;
        }

        key.name = self.canonical(key.spaced()).into();
        key.on = named.on.as_ref().map(|on| self.kept(on.table()).into());

        if let Some(parameters) = &named.parameters {
            key.arguments = Some(self.arguments(named.kind, parameters));
        }

        if let Some(on) = key.on.as_ref().filter(|_| key.is(ObjectKind::Trigger)) {
            let temporary = on.schema.as_deref() == Some(TEMPORARY);

            if self.engine == Engine::Postgres || (self.engine == Engine::Sqlite && temporary) {
                key.name.schema.clone_from(&on.schema);
            }
        }

        Ok(key)
    }

    /// What `named` names, by the name it is found by: a temporary one hides
    /// any other unless that is written with its schema. When building a
    /// schema, arguments that can't be read can't tell one from another.
    pub(super) fn key_of(&mut self, named: &Named) -> Result<Key, FoldErrorKind<M>> {
        let mut key = self.key(named)?;

        if key.kind.is_relation() {
            key.name = self.kept(named.name.table()).into();
        } else if key.is(ObjectKind::Trigger)
            && self.engine == Engine::Sqlite
            && named.name.schema.is_none()
        {
            let hiding = Key {
                name: Lifetime::Temporary.placed(key.name.clone()),
                ..key.clone()
            };

            if self
                .reader
                .objects
                .find(self.engine, self.mode, &hiding)
                .is_some()
            {
                key = hiding;
            }
        }

        self.readable(&key)?;

        Ok(key)
    }

    /// Refuses arguments that can't be read when building a schema.
    fn readable(&mut self, key: &Key) -> Result<(), FoldErrorKind<M>> {
        let known = key
            .arguments
            .iter()
            .flat_map(Arguments::each)
            .all(Argument::is_known);

        if known || self.mode == Mode::Check {
            Ok(())
        } else {
            self.unreadable()
        }
    }

    pub(super) fn sql_create_object(
        &mut self,
        by: &M,
        new: &NewObject,
    ) -> Result<(), FoldErrorKind<M>> {
        if self.may_change(&new.called) {
            self.unreadable()?;
        }

        let mut key = self.key(&new.named)?;
        let mut links = new.links.clone();

        self.readable(&key)?;

        if key.is_given() {
            return Ok(());
        }

        if let Some(parameters) = &new.named.parameters {
            self.takes_nothing_gone(parameters)?;
        }

        if key.is(ObjectKind::Trigger) {
            self.trigger_parts(&key, &links)?;
        }

        if key.is(ObjectKind::View) && self.engine == Engine::Postgres {
            let temporary = |own: &Qualified| self.kept(own.table()).schema == Some(TEMPORARY);

            if links.reads.iter().any(temporary) {
                key.name = Lifetime::Temporary.placed(key.name);
            }
        }

        links.canonical(|name| self.canonical(name).into());
        self.add_types(&mut links, new);

        self.find_columns(&mut links);

        let existing = self.standing(&mut key, new.existing)?;

        if existing == Standing::Kept {
            return Ok(());
        }

        if key.is(ObjectKind::Extension) {
            self.extend();
        } else if key.is(ObjectKind::Schema) && self.mode == Mode::Check {
            self.uncertain();
        }

        let mut made = self.made(by);

        if existing == Standing::Unsure {
            made.doubt();
        }

        if new.schedule.goes() {
            made.doubt();
        }

        let object = Object {
            schedule: new.schedule,
            ..Object::new(made, key, links)
        };

        self.put_object(object, new)
    }

    /// Whether what `key` names can be made, and what becomes of one there is.
    /// The key gets what a procedure is also named by.
    fn standing(
        &mut self,
        key: &mut Key,
        existing: Existing,
    ) -> Result<Standing, FoldErrorKind<M>> {
        let unique = key.unique();
        let full = std::mem::replace(key, unique);
        let found = self.certain_named(key)?;

        if let Some((object, by, replaceable)) = found {
            return match existing {
                Existing::Keep if self.keeps(key) => Ok(Standing::Kept),
                Existing::Replace if replaceable => {
                    self.forget(key);
                    *key = full;

                    Ok(Standing::Free)
                }
                _ => Err(FoldErrorKind::Exists { object, by }),
            };
        }

        self.placed(key)?;
        self.doubt_near(key);

        let certain = matches!(
            key.kind,
            Kind::Object(ObjectKind::Schema | ObjectKind::Extension)
        );
        let unsure = self.mode == Mode::Check && existing == Existing::Keep && !certain;

        self.forget(key);
        *key = full;

        Ok(if unsure {
            Standing::Unsure
        } else {
            Standing::Free
        })
    }

    /// Whether `IF NOT EXISTS` passes over what `key` names, which there is:
    /// MySQL refuses the name of a trigger on another table. When checking, one
    /// that is written differently may be the same.
    fn keeps(&self, key: &Key) -> bool {
        self.engine != Engine::MySql
            || !key.is(ObjectKind::Trigger)
            || self
                .reader
                .objects
                .find(self.engine, self.mode, key)
                .is_some_and(|at| {
                    let own = &self.reader.objects.living[at].key;

                    own.shares_table(self.engine, self.mode, key)
                })
    }

    /// What certainly has the name of `key` already: what to call it, who made
    /// it, and whether `OR REPLACE` can take its place.
    fn certain_named(
        &self,
        key: &Key,
    ) -> Result<Option<(SchemaObject, M, bool)>, FoldErrorKind<M>> {
        let certain = |made: &Made<M>| made.certain(self.epoch);
        let same = |own: &&Object<M>| {
            own.key.compare(self.engine, self.mode, key) == Match::Same && !key.is_temporary()
        };
        let living = self
            .reader
            .objects
            .living
            .iter()
            .filter(same)
            .find(|own| certain(&own.made));

        if let Some(own) = living {
            let same = own.key.kind == key.kind;

            return Ok(Some((own.key.object(), own.made.by.clone(), same)));
        }

        let table = key
            .kind
            .is_relation()
            .then(|| self.find_table(key.name.table()))
            .flatten()
            .filter(|&at| certain(&self.tables[at].made));

        Ok(table.map(|at| {
            let object = self.object(Scope::Database, self.tables[at].name());

            (object, self.tables[at].made.by.clone(), false)
        }))
    }

    /// Forgets what `key` names and that it was gone, since it is made again.
    fn forget(&mut self, key: &Key) {
        let (engine, mode) = (self.engine, self.mode);

        if key.kind.is_relation() {
            self.unbury(Scope::Database, key.name.table());
            self.give_up(key.name.table());
            self.reader.objects.forget(engine, key.name.table());
        } else {
            self.reader
                .objects
                .living
                .retain(|own| own.key.compare(engine, mode, key) != Match::Same);
            self.reader.objects.unbury(engine, mode, key);
        }
    }

    /// Makes what may be what `key` names under another spelling uncertain,
    /// and says whether there was any.
    pub(super) fn doubt_near(&mut self, key: &Key) -> bool {
        let aliased = key.kind.is_relation() && {
            let name = key.name.table();

            self.touch(name);
            self.aliased(name)
        };

        self.reader.objects.doubt_near(self.engine, self.mode, key) || aliased
    }

    /// Adds `object`, unless a relation that isn't certain has its name, or it
    /// is the sequence of a column.
    fn put_object(
        &mut self,
        mut object: Object<M>,
        new: &NewObject,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = object.key.name.table();

        if object.key.kind.is_relation() && self.relation_taken(name, name.name) {
            return Ok(());
        }

        if let Some(owner) = &new.owner {
            match self.owning(owner)? {
                Some((table, column)) => {
                    self.tables[table].columns[column]
                        .sequences
                        .insert(0, object.key.name.name);

                    return Ok(());
                }
                None => object.made.doubt(),
            }
        }

        self.reader.objects.living.push(object);

        Ok(())
    }

    /// An extension may bring back whatever is gone.
    pub(super) fn extend(&mut self) {
        self.reader.objects.extended = true;
        self.graves.doubt(|_| true);

        for own in &mut self.reader.objects.gone {
            own.end = None;
        }
    }

    /// Refuses to create `name` if a certain relation that isn't a table has
    /// it, or if its schema is gone.
    pub(in crate::fold) fn room(&self, name: Name<'_>) -> Result<(), FoldErrorKind<M>> {
        let relation = match name.space {
            Space::Table => true,
            Space::Type => self.engine == Engine::Postgres,
            Space::Index => self.engine != Engine::MySql,
            _ => return Ok(()),
        };
        let table = Name {
            space: Space::Table,
            ..name
        };
        let found = self
            .reader
            .objects
            .relation(self.engine, table)
            .filter(|own| relation && own.made.certain(self.epoch))
            .filter(|own| match own.key.kind {
                Kind::Object(kind) => name.space != Space::Type || kind != ObjectKind::Sequence,
                _ => false,
            });

        if let Some(own) = found {
            return Err(FoldErrorKind::Exists {
                object: own.key.object(),
                by: own.made.by.clone(),
            });
        }

        match name.schema {
            Some(schema) => self.schema_not_gone(schema),
            None => Ok(()),
        }
    }

    /// Refuses to give something the name of `key` if a certain relation that
    /// shares it has it, or if its schema is gone.
    pub(super) fn placed(&self, key: &Key) -> Result<(), FoldErrorKind<M>> {
        if key.kind.is_relation() {
            return self.room(key.name.table());
        }

        match &key.name.schema {
            Some(schema) => self.schema_not_gone(schema),
            None => Ok(()),
        }
    }
}

/// What becomes of something to create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// It is made.
    Free,
    /// It is made, unless there was one no step tells of.
    Unsure,
    /// There is one, which stays.
    Kept,
}
