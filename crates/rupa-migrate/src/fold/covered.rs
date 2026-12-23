//! The schema a snapshot leaves, given what the migrations it covers left. If
//! rupa can't read all of its body, those stand for it. They also tell of
//! enums what the snapshot doesn't: the order their labels were added in,
//! which decides the bits of sets, and, where the snapshot is written in SQL,
//! which enum a column is of, with the enums themselves on an engine without
//! types of one's own.

use super::names::{self, Name, Space};
use super::parts::{LabelState, Made, Origin, TypeBody, TypeState, TypeUse};
use super::step::only_steps;
use super::{Context, Graves, Mode};
use crate::{CatalogEntry, Engine, Plan};

impl<M: Clone> Context<M> {
    /// The schema the migrations `snapshot` covers, out of `incrementals`,
    /// leave after this one.
    pub(crate) fn covered_by<'e>(
        &self,
        snapshot: &CatalogEntry,
        incrementals: impl IntoIterator<Item = &'e CatalogEntry>,
        by: impl Fn(&CatalogEntry) -> M,
    ) -> Self {
        let mut covered = self.clone();
        let entries = incrementals
            .into_iter()
            .filter(|entry| entry.version <= snapshot.version);

        for entry in entries {
            covered.follow_body(&by(entry), entry.plan.as_ref());
        }

        covered.unknown.clear();

        covered
    }

    /// The schema a snapshot of the plan `snapshot`, that of `by`, starts
    /// from, where the migrations it covers left this one: an empty one, or
    /// this one with nothing certain if not all of its steps can be read.
    pub(crate) fn start_of(&self, by: &M, snapshot: Option<&Plan>) -> Self {
        if snapshot.is_some_and(|plan| self.tells_all(by, plan)) {
            return self.beside(Mode::Check);
        }

        let mut start = self.clone();

        start.uncertain();
        start.unknown.clear();

        start
    }

    /// Takes from `covered`, the schema the migrations a snapshot covers left,
    /// what the snapshot, which this schema starts from, doesn't tell of enums.
    /// `snapshot` is its plan, unless it is a script.
    pub(crate) fn adopt(&mut self, covered: &Self, snapshot: Option<&Plan>) {
        let has_sql = snapshot.is_none_or(|plan| !only_steps(plan));

        if has_sql {
            self.adopt_columns(covered);
        }

        if has_sql && self.engine != Engine::Postgres {
            self.adopt_types(covered);
        }

        self.adopt_bits(covered);
    }

    /// Takes the enums, which SQL can't declare here.
    fn adopt_types(&mut self, covered: &Self) {
        let epoch = self.epoch;
        let made = |made: &Made<M>| Made {
            by: made.by.clone(),
            since: match made.certain(covered.epoch) {
                true => epoch,
                false => u32::MAX,
            },
        };

        for own in &covered.types {
            let name = self.canonical(own.name());
            let TypeBody::Enum(labels) = &own.body else {
                continue;
            };

            if self.find_type(name).is_some() {
                continue;
            }

            let labels = labels.iter().map(|label| LabelState {
                made: made(&label.made),
                name: label.name.clone(),
            });

            self.types.push(TypeState {
                made: made(&own.made),
                ty: name.into(),
                body: TypeBody::Enum(labels.collect()),
                comment: own.comment.clone(),
                docs: own.docs.clone(),
                not_null: None,
                graves: Graves::new(),
            });
        }
    }

    /// Tells the columns SQL made of which enum they are, where a step made
    /// the same column of one before. Where the snapshot shows no such
    /// column, and doesn't tell of the enum itself, one is missed.
    fn adopt_columns(&mut self, covered: &Self) {
        for (schema, table, columns) in covered.holders() {
            let table = Name::table(schema, table).at_home(self.engine);

            for before in columns {
                let Some(used) = &before.uses else {
                    continue;
                };
                let name = self.canonical(used.name());
                let used = TypeUse {
                    ty: name.into(),
                    ..used.clone()
                };
                let told = self.find_type(name).is_some();
                let taken = covered.lists_all(&used)
                    && self.adopt_column(table, &before.column.name, &used);

                if !taken && !told {
                    self.missed.push(used);
                }
            }
        }
    }

    /// Whether a column of the use `used` lists the labels its enum has. One
    /// that SQL gave others on MySQL can't take each change of the enum.
    fn lists_all(&self, used: &TypeUse) -> bool {
        self.engine != Engine::MySql
            || self
                .labels_of(used.name())
                .is_none_or(|labels| labels.eq(used.labels.iter().map(String::as_str)))
    }

    /// Makes the column `column` of `table` one of the use `used`, if SQL made
    /// it as one. Whether it is of an enum by now.
    fn adopt_column(&mut self, table: Name<'_>, column: &str, used: &TypeUse) -> bool {
        let engine = self.engine;
        let state = self
            .tables
            .iter_mut()
            .filter(|own| own.name().at_home(engine).is(engine, table))
            .flat_map(|own| &mut own.columns)
            .find(|state| names::same(engine, Space::Column, &state.column.name, column));
        let Some(state) = state else {
            return false;
        };

        if state.may_be_of(engine, used) {
            state.origin = Origin::Covered;
            state.uses = Some(used.clone());
        }

        state.uses.is_some()
    }
}
