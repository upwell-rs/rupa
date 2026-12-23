//! Dropping what has a name and is neither a table nor a type.

use crate::fold::graves::End;
use crate::fold::names::{Name, Space};
use crate::fold::sql::named::{DropObjects, Named};
use crate::fold::sql::objects::{Key, Kind, Match, Target};
use crate::fold::sql::postgres;
use crate::fold::state::Scope;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{Engine, ObjectKind};

impl<M: Clone> Context<M> {
    pub(super) fn sql_drop_objects(
        &mut self,
        by: &M,
        dropped: &DropObjects,
    ) -> Result<(), FoldErrorKind<M>> {
        let mut gone = Vec::with_capacity(dropped.objects.len());
        let schemas = dropped
            .objects
            .iter()
            .any(|own| own.kind == Kind::Object(ObjectKind::Schema));

        for named in &dropped.objects {
            self.found_to_drop(named, dropped.if_exists, &mut gone)?;
        }

        if dropped.drops == Drops::Alone {
            if self.engine == Engine::Postgres {
                for key in &gone {
                    self.unused(key)?;
                }
            }
        } else if schemas {
            let names = dropped.objects.iter().map(|own| own.name.name.as_str());

            return self.drop_schemas(by, &names.collect::<Vec<_>>());
        } else {
            self.drop_along(by, dropped, &gone)?;
        }

        let extension = gone.iter().any(|own| own.is(ObjectKind::Extension));
        let doubted = |context: &Self| {
            let living = &context.reader.objects.living;

            living.iter().any(|own| !own.made.certain(context.epoch))
        };

        if extension && self.mode == Mode::Fold && doubted(self) {
            self.unreadable()?;
        }

        for key in gone {
            if self.is_known(&key) {
                self.remove(by, key);
            } else if key.kind.is_relation() {
                self.drop_triggers(by, key.name.table());
            }
        }

        Ok(())
    }

    /// Whether something known has the name of `key`. When building a schema
    /// there is nothing else.
    fn is_known(&self, key: &Key) -> bool {
        self.mode == Mode::Fold
            || self.reader.objects.living.iter().any(|own| own.key == *key)
            || (key.kind.is_relation() && self.is_relation(key.name.table()))
    }

    /// Adds what `named` names to `gone`, refusing what a certain step
    /// dropped. What isn't known is noted, unless it may be missing.
    fn found_to_drop(
        &mut self,
        named: &Named,
        if_exists: bool,
        gone: &mut Vec<Key>,
    ) -> Result<(), FoldErrorKind<M>> {
        let key = self.key_of(named)?;

        if self.drops_loadable(&key, gone) {
            return Ok(());
        }

        if key.is(ObjectKind::Trigger)
            && self.engine == Engine::Postgres
            && !if_exists
            && !self.trigger_table(&key)?
        {
            self.doubt_near(&key);

            return Ok(());
        }

        let found = self.fitting(&key);

        if found.len() > 1 && self.mode == Mode::Fold {
            self.unreadable()?;
        }

        if found.is_empty() && !if_exists && !key.is_temporary() {
            self.missing(&key)?;
        }

        self.doubt_near(&key);

        if found.is_empty() {
            gone.push(key);
        } else {
            let living = &self.reader.objects.living;

            gone.extend(found.into_iter().map(|at| living[at].key.clone()));
        }

        Ok(())
    }

    /// Whether `DROP FUNCTION` finds a function of a library before the one of
    /// a schema that `key` names, as MySQL does. It is added to `gone`, but if
    /// it may not be there both only may be gone.
    fn drops_loadable(&mut self, key: &Key, gone: &mut Vec<Key>) -> bool {
        let loadable = Key::new(Kind::Loadable, key.name.clone());
        let own = key.is(ObjectKind::Function) && key.name.schema.is_none();
        let Some(&at) = self.fitting(&loadable).first().filter(|_| own) else {
            return false;
        };

        if self.reader.objects.living[at].made.certain(self.epoch) {
            gone.push(self.reader.objects.living[at].key.clone());

            return true;
        }

        for at in self.fitting(key).into_iter().chain([at]) {
            self.reader.objects.living[at].made.doubt();
        }

        true
    }

    /// The positions of what `key` names: every routine of its name if it has
    /// no arguments, since then there is only one that fits it.
    pub(super) fn fitting(&self, key: &Key) -> Vec<usize> {
        let (engine, mode) = (self.engine, self.mode);
        let is = |own: &Key| match key.arguments {
            None => own.alike(engine, mode, key) == Match::Same,
            Some(_) => own.compare(engine, mode, key) == Match::Same,
        };
        let on = |own: &Key| {
            !key.is(ObjectKind::Trigger) || own.compare(engine, mode, key) == Match::Same
        };

        self.reader
            .objects
            .living
            .iter()
            .enumerate()
            .filter(|(_, own)| key.fits(&own.key) && is(&own.key) && on(&own.key))
            .map(|(at, _)| at)
            .collect()
    }

    /// Refuses `key`, which nothing known has, if a certain step dropped or
    /// renamed it. Otherwise it is noted when checking, unless something may
    /// have it after all.
    pub(super) fn missing(&mut self, key: &Key) -> Result<(), FoldErrorKind<M>> {
        let near = self.is_near(key);

        if !near
            && let Some((gone, end)) = self.end_of(key)
            && end.since == self.epoch
        {
            let named = if key.arguments.is_some() { key } else { gone };

            return Err(end.refuse(named.object()));
        }

        let told = near || self.end_told(key) || self.epoch > 0;

        if self.mode == Mode::Check && !told && !self.comes_with_server(key) {
            self.note_object(key);
        }

        Ok(())
    }

    /// Whether something known may be what `key` names, by another spelling or
    /// as something of another kind.
    fn is_near(&self, key: &Key) -> bool {
        let (engine, mode) = (self.engine, self.mode);
        let objects = &self.reader.objects;
        let near = |own: &Key| own.compare(engine, mode, key) == Match::Near;
        let living = objects.living.iter().any(|own| {
            near(&own.key)
                || (own.key.compare(engine, mode, key) == Match::Same && !key.fits(&own.key))
        });
        let relation = key.kind.is_relation() && {
            let name = key.name.table();

            self.is_relation(name) || self.find_table(name).is_some() || self.aliased(name)
        };

        living || relation || (mode == Mode::Check && objects.gone.iter().any(|own| near(&own.key)))
    }

    /// Whether how `key` went is told, though it may be there after all.
    fn end_told(&self, key: &Key) -> bool {
        let gone = self.reader.objects.gone.iter();
        let buried = key.kind.is_relation()
            && self
                .graves
                .find(self.engine, key.name.table())
                .is_some_and(|end| end.is_none());

        buried
            || gone
                .filter(|own| own.end.is_none())
                .any(|own| own.key.alike(self.engine, self.mode, key) == Match::Same)
    }

    /// What `key` names that is gone, and how it went, if that is known. All that had its name are gone if one
    /// was dropped without its arguments.
    fn end_of<'a>(&'a self, key: &'a Key) -> Option<(&'a Key, &'a End<M>)> {
        let (engine, mode) = (self.engine, self.mode);

        if key.kind.is_relation() {
            let end = self.graves.find(engine, key.name.table()).flatten()?;

            return Some((key, end));
        }

        let is = |own: &Key| {
            own.compare(engine, mode, key) == Match::Same
                || (own.alike(engine, mode, key) == Match::Same
                    && (own.arguments.is_none() || mode == Mode::Fold && key.arguments.is_none()))
        };

        self.reader
            .objects
            .gone
            .iter()
            .filter(|own| key.fits(&own.key) && is(&own.key))
            .find_map(|own| Some((&own.key, own.end.as_ref()?)))
    }

    /// Whether the server may have what `key` names without any migration.
    fn comes_with_server(&self, key: &Key) -> bool {
        let name = key.name.name.as_str();
        let extended = self.reader.objects.extended;

        key.is_given()
            || self.is_own_schema(key.name.schema.as_deref())
            || match key.kind {
                Kind::Object(ObjectKind::Schema) => self.is_own_schema(Some(name)),
                Kind::Object(ObjectKind::Extension) => extended,
                kind if kind.is_routine() => {
                    extended || (self.engine == Engine::Postgres && postgres::is_known_call(name))
                }
                _ => false,
            }
    }

    /// Takes away what `key` names, which `by` drops, with the triggers on it.
    /// How something went that every database starts with isn't kept, as
    /// nothing tells either that it is there.
    pub(super) fn remove(&mut self, by: &M, key: Key) {
        let (engine, mode) = (self.engine, self.mode);
        let end = self.end(by, None);

        if key.is_given() {
            return;
        }

        if !key.kind.is_relation() {
            self.reader.objects.living.retain(|own| own.key != key);

            if !key.is_temporary() {
                self.reader.objects.bury(engine, mode, key, end);
            }

            return;
        }

        let name = key.name.table();

        self.forget_aside(name);
        self.drop_triggers(by, name);

        if !key.is_temporary() {
            self.bury_relation(key.kind, name, end);
        }
    }

    /// Records how the relation `name` of `kind` went.
    pub(super) fn bury_relation(&mut self, kind: Kind, name: Name<'_>, end: Option<End<M>>) {
        let kind = match kind {
            Kind::Object(kind) => Some(kind),
            _ => None,
        };
        let end = end.map(|end| End { kind, ..end });
        let table = Name {
            space: Space::Table,
            ..name
        };

        if self.find_table(table).is_none() {
            self.bury(Scope::Database, table, end);
        }
    }

    /// Takes along what `CASCADE` does with `gone`.
    fn drop_along(
        &mut self,
        by: &M,
        dropped: &DropObjects,
        gone: &[Key],
    ) -> Result<(), FoldErrorKind<M>> {
        let views = dropped.objects.iter().all(|own| {
            matches!(
                own.kind,
                Kind::Object(ObjectKind::View | ObjectKind::MaterializedView)
            )
        });
        let triggers = dropped
            .objects
            .iter()
            .all(|own| own.kind == Kind::Object(ObjectKind::Trigger));

        if triggers {
            return Ok(());
        }

        let targets = gone.iter().map(|key| self.target(key)).collect();

        self.take_along(by, targets)?;

        if self.mode == Mode::Check && !views {
            self.uncertain();
        }

        Ok(())
    }

    /// What goes with `key` is looked for by this.
    pub(super) fn target(&self, key: &Key) -> Target {
        match key.kind {
            Kind::Object(ObjectKind::Sequence) => Target::Sequence(key.name.clone()),
            kind if kind.is_routine() => Target::Routine {
                key: key.clone(),
                overloaded: self.reader.objects.is_overloaded(key),
            },
            _ => Target::Relation(key.name.clone()),
        }
    }
}
