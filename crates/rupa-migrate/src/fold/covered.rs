//! The schema a snapshot leaves, given what the migrations it covers left. If
//! rupa can't read all of its body, those stand for it. They also tell of
//! enums what the snapshot doesn't: the order their labels were added in,
//! which decides the bits of sets, and, where the snapshot is written in SQL,
//! which enum a column is of, with the enums themselves on an engine without
//! types of one's own.

use super::bits::LabelBits;
use super::enum_bits::{EnumBits, Life, is_home};
use super::label_bit::{Kept, Told};
use super::names::{self, Name, Qualified, Space};
use super::parts::{ColumnState, Form, LabelState, Made, Origin, TypeBody, TypeState, TypeUse};
use super::step::only_steps;
use super::stored::joined;
use super::{Context, Graves, Mode};
use crate::{CatalogEntry, Engine, Plan};

impl LabelBits {
    /// Takes from `covered`, the same enum as the migrations before a
    /// snapshot left it, what the snapshot doesn't say: it lists the labels,
    /// but not in which order they were added, nor which the application's
    /// enum has beside them.
    pub(super) fn adopt(&mut self, covered: Option<&Self>) {
        let before = |label: &str| covered.and_then(|covered| covered.find(label));
        let certain = covered.is_some_and(|covered| !covered.is_unsure())
            && self.labels.iter().all(|own| before(&own.label).is_some());
        let missed = covered
            .into_iter()
            .flat_map(|covered| &covered.labels)
            .filter(|before| before.contradicted || before.told == Told::Enum);

        for own in &mut self.labels {
            match before(&own.label) {
                Some(before) if own.told == Told::Enum => {
                    own.contradicted |=
                        before.contradicted || (before.told == Told::Enum && before.bit != own.bit);
                }
                Some(before) if own.is_listed() && before.is_listed() => own.told = before.told,
                Some(before) => {
                    own.bit = before.bit;
                    own.contradicted |= before.contradicted;
                    own.told = match before.told {
                        Told::Unread if certain => Told::Order,
                        Told::Unread | Told::Unsure => Told::Untold,
                        Told::Listed => Told::Order,
                        told => told,
                    };
                }
                None if own.told == Told::Enum => {}
                None => own.doubt(),
            }
        }

        for before in missed {
            if self.find(&before.label).is_none() {
                self.labels.push(before.clone());
            }
        }

        self.number_listed();
    }
}

impl Context<()> {
    /// The schema a snapshot of the plan `snapshot` makes, which stands for the
    /// migrations that left this one. What it doesn't tell, they do.
    pub(crate) fn replaced_by(self, snapshot: Option<&Plan>) -> Self {
        let mut context = self.start_of(&(), snapshot);

        context.follow_body(&(), snapshot);
        context.unknown.clear();
        context.adopt(&self, snapshot);

        context
    }
}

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
    pub(super) fn start_of(&self, by: &M, snapshot: Option<&Plan>) -> Self {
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
    /// `snapshot` is its plan, unless it is a script. If it covers none, or
    /// all of them say that they change no table or type, it tells everything.
    pub(super) fn adopt(&mut self, covered: &Self, snapshot: Option<&Plan>) {
        let has_sql = snapshot.is_none_or(|plan| !only_steps(plan));

        if !covered.followed {
            return;
        }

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

    /// Takes the bits of the enums and of the sets from `covered`, the schema
    /// the migrations before a snapshot left, which this one starts from.
    fn adopt_bits(&mut self, covered: &Self) {
        for own in &mut self.bits {
            let before = covered.bits_of(own.ty.ty());

            if own.life == Life::Named && before.is_some_and(|before| before.life == Life::Dropped)
            {
                own.life = Life::Dropped;
            }

            own.bits.adopt(before.map(|before| &before.bits));
        }

        for before in covered.bits.iter().filter(|own| covered.is_left(own)) {
            let name = self.canonical(before.ty.ty());

            if self.bits_of(name).is_none() {
                let mut bits = before.bits.clone();

                bits.move_to(covered.epoch, self.epoch);
                self.bits.push(EnumBits {
                    ty: name.into(),
                    bits,
                    life: before.life,
                });
            }
        }

        let tables = self
            .tables
            .iter_mut()
            .map(|own| (Qualified::from(own.name()), &mut own.columns));
        let strays = self
            .strays
            .iter_mut()
            .map(|own| (own.table.clone(), &mut own.columns));

        for (table, columns) in tables.chain(strays) {
            for state in columns {
                let before = covered.held(table.table(), &state.column.name);

                if let Some(used) = state.uses.as_mut().filter(|used| used.form == Form::Set) {
                    let kept = before.and_then(|before| covered.kept_by(before, Some(used)));

                    used.kept.extend(kept.unwrap_or_default());
                } else if let Some(bits) = &mut state.bits {
                    let before = before.and_then(|before| covered.stored_by(before));

                    bits.adopt(before.as_ref());
                }
            }
        }
    }

    /// The column `column` of `table`, whether or not a step made the table.
    fn held(&self, table: Name<'_>, column: &str) -> Option<&ColumnState<M>> {
        let engine = self.engine;

        self.holders()
            .filter(|&(schema, name, _)| is_home(engine, Name::table(schema, name), table))
            .flat_map(|(.., columns)| columns)
            .find(|state| names::same(engine, Space::Column, &state.column.name, column))
    }

    /// The bits that sets of `used` have if they come from the column `before`.
    /// Those of the enum itself are no others.
    pub(super) fn kept_by(&self, before: &ColumnState<M>, used: Option<&TypeUse>) -> Option<Kept> {
        match (&before.uses, used) {
            (Some(own), Some(used)) if own.is_set_of(self.engine, used.name()) => {
                Some(own.kept.clone())
            }
            _ => Some(self.stored_by(before)?.kept(self.epoch)),
        }
    }

    /// The bits the sets in the column `state` keep, if it holds sets of an
    /// enum.
    fn stored_by(&self, state: &ColumnState<M>) -> Option<LabelBits> {
        match &state.uses {
            Some(used) if used.form == Form::Set => {
                Some(joined(&self.bits_of(used.name())?.bits, used))
            }
            Some(_) => None,
            None => state.bits.clone(),
        }
    }
}
