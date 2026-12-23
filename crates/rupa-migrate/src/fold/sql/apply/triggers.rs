//! Triggers, which go with their table.

use crate::fold::names::Name;
use crate::fold::sql::objects::{Arguments, Key, Kind, Links};
use crate::fold::state::Unknown;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{Engine, ObjectKind};

/// PostgreSQL's own functions for triggers.
const BUILT_IN: [&str; 3] = [
    "suppress_redundant_updates_trigger",
    "tsvector_update_trigger",
    "tsvector_update_trigger_column",
];

impl<M: Clone> Context<M> {
    /// Checks the table and the function of the trigger `key`, which is to be
    /// made.
    pub(super) fn trigger_parts(
        &mut self,
        key: &Key,
        links: &Links,
    ) -> Result<(), FoldErrorKind<M>> {
        self.trigger_table(key)?;

        let Some(function) = &links.executes else {
            return Ok(());
        };

        if BUILT_IN.contains(&function.name.as_str()) {
            return Ok(());
        }

        let function = Key {
            arguments: Some(Arguments {
                inputs: Vec::new(),
                all: None,
            }),
            ..Key::new(
                Kind::Object(ObjectKind::Function),
                self.canonical(function.table()).into(),
            )
        };

        if self.fitting(&function).is_empty() {
            self.missing(&function)?;
        }

        Ok(())
    }

    /// Whether the table or view of the trigger `key` is known, refusing one
    /// that is gone.
    pub(super) fn trigger_table(&mut self, key: &Key) -> Result<bool, FoldErrorKind<M>> {
        let Some(on) = &key.on else {
            return Ok(true);
        };

        if self.is_aside(on.table()) {
            return Ok(true);
        }

        Ok(self.table(on.table())?.is_some())
    }

    /// Whether `key` is a trigger of PostgreSQL on a table that isn't known.
    /// What may be meant by it is then uncertain, and there is nothing else to
    /// do with a statement on it.
    pub(super) fn on_unknown_table(&mut self, key: &Key) -> Result<bool, FoldErrorKind<M>> {
        if !key.is(ObjectKind::Trigger)
            || self.engine != Engine::Postgres
            || self.trigger_table(key)?
        {
            return Ok(false);
        }

        self.doubt_near(key);

        Ok(true)
    }

    /// Drops the triggers on the table or view `table`, which goes. What is on
    /// one of another spelling may go too.
    pub(in crate::fold) fn drop_triggers(&mut self, by: &M, table: Name<'_>) {
        let (engine, mode) = (self.engine, self.mode);
        let gone: Vec<_> = self
            .reader
            .objects
            .living
            .extract_if(.., |own| own.is_trigger_on(engine, table))
            .collect();

        for own in gone {
            if engine != Engine::Postgres && !own.key.is_temporary() {
                let end = self.dropped_along(by, &own.made);

                self.reader.objects.bury(engine, mode, own.key, end);
            }
        }

        if mode == Mode::Check {
            for own in &mut self.reader.objects.living {
                let near = own.key.is(ObjectKind::Trigger)
                    && own
                        .key
                        .on
                        .as_ref()
                        .is_some_and(|on| on.table().may_be(engine, table));

                if near {
                    own.made.doubt();
                }
            }
        }
    }

    /// Notes that no step made what `key` names.
    pub(super) fn note_object(&mut self, key: &Key) {
        self.note(Unknown::Name(key.object()));
    }
}
