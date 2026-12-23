//! What the migrations a snapshot covers tell of enums and the snapshot
//! doesn't: the order their labels were added in, which decides the bits of
//! sets, and, where the snapshot is written in SQL, which enum a column is
//! of, with the enums themselves on an engine without types of one's own.

use super::names::{self, Name, Space};
use super::parts::{LabelState, Made, TypeBody, TypeState};
use super::step::only_steps;
use super::{Context, Graves};
use crate::{Engine, Plan};

impl<M: Clone> Context<M> {
    /// Takes from `covered`, the schema the migrations a snapshot covers left,
    /// what the snapshot, which this schema starts from, doesn't tell of enums.
    /// `snapshot` is its plan, unless it is a script.
    pub(super) fn adopt(&mut self, covered: &Self, snapshot: Option<&Plan>) {
        let has_sql = snapshot.is_none_or(|plan| !only_steps(plan));

        if has_sql && self.engine != Engine::Postgres {
            self.adopt_types(covered);
        }

        if has_sql {
            self.adopt_columns(covered);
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
    /// the same column of one before.
    fn adopt_columns(&mut self, covered: &Self) {
        let engine = self.engine;

        for (schema, table, columns) in covered.holders() {
            let table = Name::table(schema, table).at_home(engine);
            let Some(at) = self
                .tables
                .iter()
                .position(|own| own.name().at_home(engine).is(engine, table))
            else {
                continue;
            };

            for before in columns {
                let Some(used) = &before.uses else {
                    continue;
                };
                let ty = self.canonical(used.name()).into();
                let state = self.tables[at].columns.iter_mut().find(|state| {
                    let name = &state.column.name;

                    names::same(engine, Space::Column, name, &before.column.name)
                });

                if let Some(state) = state.filter(|state| state.may_be_of(engine, used)) {
                    let mut used = used.clone();

                    used.ty = ty;
                    state.uses = Some(used);
                }
            }
        }
    }
}
