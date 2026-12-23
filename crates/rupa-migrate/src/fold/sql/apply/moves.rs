//! Renaming, moving and altering what has a name and is neither a table nor a
//! type.

use crate::fold::names::{Name, Qualified};
use crate::fold::sql::change::NewName;
use crate::fold::sql::named::{AlterObject, Effect, RenameObject};
use crate::fold::sql::objects::{Key, Kind, Links, Match, Object};
use crate::fold::sql::reader::Former;
use crate::fold::sql::schedule::Schedule;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{Engine, ObjectKind};

impl<M: Clone> Context<M> {
    pub(super) fn sql_rename_object(
        &mut self,
        by: &M,
        renamed: &RenameObject,
    ) -> Result<(), FoldErrorKind<M>> {
        let RenameObject {
            object,
            to,
            if_exists,
        } = renamed;

        if object.kind.is_relation() {
            let name = object.name.table();

            if *if_exists && self.is_missing(name) {
                return Ok(());
            }

            return self.rename_relation(by, name, object.kind, to, *if_exists);
        }

        let key = self.key_of(object)?;

        if key.is(ObjectKind::Trigger)
            && self.engine == Engine::Postgres
            && !self.trigger_table(&key)?
        {
            self.doubt_near(&key);

            return Ok(());
        }

        if key.is(ObjectKind::Schema)
            && let NewName::Name(to) = to
        {
            self.used(&key, *if_exists)?;
            self.rename_schema(&key.name.name, to)?;
        }

        self.rename_other(by, key, to, *if_exists)
    }

    /// Gives what `key` names, which isn't a relation, the name `to`.
    fn rename_other(
        &mut self,
        by: &M,
        key: Key,
        to: &NewName,
        if_exists: bool,
    ) -> Result<(), FoldErrorKind<M>> {
        let (engine, mode) = (self.engine, self.mode);
        let found = self.used(&key, if_exists)?;
        let known = found.map(|at| self.reader.objects.living[at].key.clone());
        let old = known.unwrap_or(key);
        let mut new = Key {
            kind: old.kind,
            name: self.renamed(old.spaced(), to).into(),
            arguments: old.arguments.clone(),
            on: old.on.clone(),
        };
        let all = new.take_all();

        if let Some(own) = self
            .reader
            .objects
            .living
            .iter()
            .filter(|own| own.key != old && own.made.certain(self.epoch))
            .find(|own| own.key.compare(engine, mode, &new) == Match::Same)
        {
            return Err(FoldErrorKind::Exists {
                object: own.key.object(),
                by: own.made.by.clone(),
            });
        }

        self.placed(&new)?;

        let end = self.moved(by, old.spaced(), new.spaced());

        let moved = found.map(|at| self.reader.objects.living.remove(at));

        self.reader
            .objects
            .living
            .retain(|own| own.key.compare(engine, mode, &new) != Match::Same);
        self.reader.objects.unbury(engine, mode, &new);
        new.put_all(all);

        if old.kind.is_routine() {
            self.reader
                .objects
                .renamed_routine(engine, mode, &old, &new);
            self.reader.former.push(Former::of(&old.name.name, to));
        }

        match moved {
            Some(own) => {
                if !new.is_given() {
                    let own = Object { key: new, ..own };

                    self.reader.objects.living.push(own);
                }

                self.reader.objects.bury(engine, mode, old, end);
            }
            None if mode == Mode::Check => self.maybe(by, new),
            None if old.is_given() => {
                let made = self.made(by);

                self.reader
                    .objects
                    .living
                    .push(Object::new(made, new, Links::new()));
            }
            None => {}
        }

        Ok(())
    }

    /// Keeps `key` as something that may be there.
    fn maybe(&mut self, by: &M, key: Key) {
        let mut made = self.made(by);

        made.doubt();
        self.reader
            .objects
            .living
            .push(Object::new(made, key, Links::new()));
    }

    /// The position of what `key` names, which a statement changes, refusing
    /// what a certain step dropped.
    fn used(&mut self, key: &Key, if_exists: bool) -> Result<Option<usize>, FoldErrorKind<M>> {
        let found = self.fitting(key);

        if found.len() > 1 {
            if self.mode == Mode::Fold {
                self.unreadable()?;
            }

            for at in found {
                self.reader.objects.living[at].made.doubt();
            }

            return Ok(None);
        }

        if found.is_empty() && !if_exists && !key.is_temporary() {
            self.missing(key)?;
        }

        self.doubt_near(key);

        Ok(found.first().copied())
    }

    pub(super) fn sql_alter_object(
        &mut self,
        by: &M,
        altered: &AlterObject,
    ) -> Result<(), FoldErrorKind<M>> {
        let key = self.key_of(&altered.object)?;

        if key.is(ObjectKind::Trigger)
            && self.engine == Engine::Postgres
            && !self.trigger_table(&key)?
        {
            self.doubt_near(&key);

            return Ok(());
        }

        let found = self.used(&key, altered.if_exists)?;

        match &altered.effect {
            Effect::None => {}
            Effect::Uncertain => {
                if let Some(at) = found {
                    self.reader.objects.living[at].made.doubt();
                }
            }
            Effect::Extended(home) => {
                self.extend();

                if let Some((at, home)) = found.zip(home.as_ref()) {
                    self.reader.objects.living[at].links.home = Some(home.clone());
                }
            }
            Effect::Scheduled(schedule, to) => {
                if let Some(at) = found {
                    self.reschedule(by, at, *schedule);
                }

                if let Some(to) = to {
                    self.rename_other(by, key, to, altered.if_exists)?;
                }
            }
            Effect::Owned(owner) => {
                let skips = self.may_skip(altered.if_exists, key.name.table());

                if !skips && !(altered.if_exists && self.is_missing(altered.object.name.table())) {
                    self.give_sequence(by, key, owner.as_ref())?;
                }
            }
        }

        Ok(())
    }

    /// Changes when the event at `at` runs. It is there, so what becomes of it
    /// is certain again if it stays from now on.
    fn reschedule(&mut self, by: &M, at: usize, new: Schedule) {
        let since = self.made(by).since;
        let own = &mut self.reader.objects.living[at];

        own.schedule = own.schedule.changed(new);

        if own.schedule.stays() {
            own.made.since = since;
        } else if own.schedule.goes() {
            own.made.doubt();
        }
    }

    /// Renames or moves a relation that isn't a table, refusing one that is
    /// gone, and when building a schema one that is missing. With `IF EXISTS`,
    /// a name that is taken only tells that there was nothing to rename.
    pub(super) fn rename_relation(
        &mut self,
        by: &M,
        written: Name<'_>,
        kind: Kind,
        to: &NewName,
        if_exists: bool,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = self.kept(written);
        let renamed = Qualified::from(self.renamed(name, to));
        let key = Key::new(kind, name.into());

        if self.is_missing(written) {
            if let Some(end) = self
                .graves
                .find(self.engine, name)
                .flatten()
                .filter(|end| end.since == self.epoch)
            {
                return Err(end.refuse(key.object()));
            }

            return Err(FoldErrorKind::Unknown {
                object: key.object(),
            });
        }

        let found = self.used(&key, if_exists)?;
        let old = match found {
            Some(at) => self.reader.objects.living[at].key.kind,
            None if self.owned_sequence(name).is_some() => Kind::Object(ObjectKind::Sequence),
            None => kind,
        };

        self.touch(renamed.table());

        let existing = self.find_table(renamed.table());

        let fresh = self.fresh(
            existing.map(|at| &self.tables[at].made),
            Scope::Database,
            renamed.table(),
        );

        if fresh.is_err() && self.may_skip(if_exists, name) {
            return Ok(());
        }

        fresh?;

        let end = self.moved(by, name, renamed.table());

        self.reader.former.push(Former::of(name.name, to));
        self.unbury(Scope::Database, renamed.table());
        self.give_up(renamed.table());
        self.reader
            .objects
            .renamed(self.engine, self.mode, name, renamed.table());

        if let Some(own) = self.owned_sequence(name) {
            own.clone_from(&renamed.name);
        } else if self.is_beside(name) {
            self.reader.objects.rename(self.engine, name, &renamed);
        } else {
            self.maybe(by, Key::new(kind, renamed));

            return Ok(());
        }

        if !key.is_temporary() {
            self.bury_relation(old, name, end);
        }

        Ok(())
    }

    /// The name of the sequence `name` in the column it belongs to.
    fn owned_sequence(&mut self, name: Name<'_>) -> Option<&mut String> {
        self.tables
            .iter_mut()
            .filter(|table| table.schema.as_deref() == name.schema)
            .flat_map(|table| &mut table.columns)
            .flat_map(|column| &mut column.sequences)
            .find(|own| *own == name.name)
    }
}
