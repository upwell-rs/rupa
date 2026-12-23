//! Which bits the sets that are stored keep, as the steps go: those of the
//! enum a column is of, and those of the enums before it whose name another
//! one took. A set column outlives its enum, since PostgreSQL keeps it in a
//! type of its own and SQLite as an integer.

use rupa_core::custom::CustomType;
use rupa_core::schema::{ColumnDef, ColumnType};

use super::bits::LabelBits;
use super::label_bit::{BitDoubt, Told};
use super::labels::LabelChange;
use super::names::{Name, Qualified};
use super::parts::{self, ColumnState, Form, TypeBody, TypeUse};
use super::{Context, spell};
use crate::Engine;

/// The bits of an enum with a name.
#[derive(Debug, Clone)]
pub(super) struct EnumBits {
    pub(super) ty: Qualified,
    pub(super) bits: LabelBits,
    /// Whether a step dropped it. Then only its sets still have its bits.
    pub(super) dropped: bool,
}

impl EnumBits {
    /// Whether the enum is `name`. The steps may name one with its schema and
    /// without it.
    fn is(&self, engine: Engine, name: Name<'_>) -> bool {
        is_home(engine, self.ty.ty(), name)
    }
}

/// Whether `a` and `b` name one type of `engine` by default.
pub(super) fn is_home(engine: Engine, a: Name<'_>, b: Name<'_>) -> bool {
    a.at_home(engine).is(engine, b.at_home(engine))
}

impl TypeUse {
    /// Whether this is a use of `ty`. A set doesn't name its type, so there
    /// the default schema makes no difference.
    pub(super) fn is_of(&self, engine: Engine, ty: Name<'_>) -> bool {
        self.name().is(engine, ty) || self.is_set_of(engine, ty)
    }

    pub(super) fn is_set_of(&self, engine: Engine, ty: Name<'_>) -> bool {
        self.form == Form::Set && is_home(engine, self.name(), ty)
    }
}

impl<M> ColumnState<M> {
    /// Lets go of the enum the column is of. If it holds sets, they keep the
    /// bits of `own`, that enum.
    fn let_go(&mut self, own: Option<&LabelBits>) {
        let Some(used) = self.uses.take().filter(|used| used.form == Form::Set) else {
            return;
        };

        self.bits = own.map(|own| joined(own, &used));
    }
}

/// The bits of `own`, the enum of `used`, with those its sets have from before.
pub(super) fn joined(own: &LabelBits, used: &TypeUse) -> LabelBits {
    let mut bits = own.clone();

    bits.join(&used.kept, used.labels.iter().map(String::as_str));

    bits
}

impl<M: Clone> Context<M> {
    /// Starts the bits of the type `name`, which is made of `body`, if it is an
    /// enum.
    pub(super) fn number_labels(&mut self, name: Name<'_>, body: &TypeBody<M>) {
        let epoch = self.epoch;
        let TypeBody::Enum(labels) = body else {
            return self.replace_bits(name, None);
        };
        let labels = labels.iter().map(|label| label.name.as_str());

        self.replace_bits(
            name,
            Some(EnumBits {
                ty: name.into(),
                bits: LabelBits::new(labels, epoch),
                dropped: false,
            }),
        );
    }

    /// Puts `new` in place of the enum `name`, or something that is no enum. A
    /// column that holds sets of the one before it is taken for one of the
    /// new enum, but keeps the bits it has.
    fn replace_bits(&mut self, name: Name<'_>, new: Option<EnumBits>) {
        let (engine, epoch) = (self.engine, self.epoch);
        let old = self
            .bits
            .iter()
            .position(|own| own.is(engine, name))
            .map(|at| self.bits.swap_remove(at).bits);

        for state in self.columns_mut() {
            let Some(used) = state
                .uses
                .as_mut()
                .filter(|used| used.is_set_of(engine, name))
            else {
                continue;
            };

            match &old {
                Some(old) if new.is_some() => used.kept.extend(old.kept(epoch)),
                old => state.let_go(old.as_ref()),
            }
        }

        self.bits.extend(new);
    }

    /// Takes what the type of the column `def` says of its bits, if it is one
    /// of an enum with a name.
    pub(super) fn hear_column(&mut self, def: &ColumnDef) {
        if let (Some(used), Some((_, ty))) = (spell::uses(def), spell::named(def.ty)) {
            let name = Qualified::from(self.known_as(self.canonical(used.name())));

            self.hear_bits(name.ty(), ty);
        }
    }

    /// Takes what a step says that names the column `def` of `table` again.
    pub(super) fn hear_again(&mut self, table: Name<'_>, def: &ColumnDef) {
        let epoch = self.epoch;

        self.hear_column(def);

        if let (Some(at), Some((_, ty))) = (self.find_table(table), spell::named(def.ty))
            && let Some(column) = self.find_column(at, def.name)
            && let Some(bits) = &mut self.tables[at].columns[column].bits
        {
            bits.hear(ty, epoch);
        }
    }

    /// Takes what the enum `ty`, which a step uses as `name`, says of its
    /// bits.
    pub(super) fn hear_bits(&mut self, name: Name<'_>, ty: &CustomType) {
        let (engine, epoch) = (self.engine, self.epoch);

        if ty.labels().is_empty() {
            return;
        }

        if self.bits_of(name).is_none() {
            self.bits.push(EnumBits {
                ty: name.into(),
                bits: LabelBits::new(ty.labels().iter().copied(), epoch),
                dropped: false,
            });
        }

        if let Some(own) = self.bits.iter_mut().find(|own| own.is(engine, name)) {
            own.bits.hear(ty, epoch);
        }
    }

    /// The bits of a set of the type `ty`, if that is an enum without a name.
    pub(super) fn unnamed_bits(&self, ty: ColumnType) -> Option<LabelBits> {
        match spell::named(ty) {
            Some((Form::Set, ty)) if ty.name.is_none() => {
                let mut bits = LabelBits::new(ty.labels().iter().copied(), self.epoch);

                bits.hear(ty, self.epoch);

                Some(bits)
            }
            _ => None,
        }
    }

    /// Makes `change` to the enum `name`.
    pub(super) fn change_bits(&mut self, name: Name<'_>, change: LabelChange<'_>) {
        let (engine, epoch) = (self.engine, self.epoch);
        let Some(own) = self.bits.iter_mut().find(|own| own.is(engine, name)) else {
            return;
        };
        let told = if own.bits.has_gap(epoch) {
            Told::Unread
        } else {
            Told::Order
        };

        own.bits.change(change, told);

        for used in self
            .columns_mut()
            .filter_map(|state| state.uses.as_mut())
            .filter(|used| used.is_set_of(engine, name))
        {
            used.kept.rename(change);
        }
    }

    /// Notes that the enum `name` may have had `label` before a step added it
    /// where it was missing.
    #[cfg(feature = "schema")]
    pub(super) fn doubt_added(&mut self, name: Name<'_>, label: &str) {
        let engine = self.engine;

        if let Some(own) = self.bits.iter_mut().find(|own| own.is(engine, name)) {
            own.bits.doubt_added(label);
        }
    }

    /// Gives the enum `name` the name `to`, which nothing else has any more.
    pub(super) fn rename_bits(&mut self, name: Name<'_>, to: Name<'_>) {
        let engine = self.engine;

        if is_home(engine, name, to) {
            return;
        }

        let renamed = self
            .bits
            .iter()
            .position(|own| own.is(engine, name))
            .map(|at| EnumBits {
                ty: to.into(),
                ..self.bits.swap_remove(at)
            });

        self.replace_bits(to, renamed);
    }

    /// Notes that the enum `name` is dropped. Its sets stay, of all its labels,
    /// but without types of one's own nothing is of it any more.
    pub(super) fn drop_bits(&mut self, name: Name<'_>) {
        let engine = self.engine;
        let labels: Option<Vec<String>> = self
            .labels_of(name)
            .filter(|_| engine != Engine::MySql)
            .map(|labels| labels.map(str::to_owned).collect());
        let own = self.bits.iter_mut().find(|own| own.is(engine, name));
        let bits = own.map(|own| {
            own.dropped = true;

            own.bits.clone()
        });

        for state in self.columns_mut() {
            let Some(used) = state.uses.as_mut().filter(|used| used.is_of(engine, name)) else {
                continue;
            };

            if let Some(labels) = labels.as_ref().filter(|_| used.form == Form::Set) {
                used.labels.clone_from(labels);
                parts::relabel(&mut state.column.ty, labels);
            }

            if engine != Engine::Postgres {
                state.let_go(bits.as_ref());
            }
        }
    }

    /// Forgets the enums that are gone, so that one that takes the name later
    /// starts anew. Where a migration can't be read, one that no step dropped
    /// may still be there, and another one may be it.
    pub(super) fn forget_gone(&mut self) {
        let mut all = std::mem::take(&mut self.bits);

        all.retain_mut(|own| {
            let left = self.is_left(own);
            let hidden = self.epoch > 0 && !own.dropped && !self.is_dropped(own.ty.ty());

            if !left && hidden {
                own.bits.doubt();
            }

            left || hidden
        });
        self.bits = all;
    }

    /// Whether a step certainly dropped or renamed the type `name`.
    fn is_dropped(&self, name: Name<'_>) -> bool {
        self.graves
            .find(self.engine, name)
            .flatten()
            .is_some_and(|end| end.since == self.epoch)
    }

    /// Whether `own` still is, as a type or in a column.
    pub(super) fn is_left(&self, own: &EnumBits) -> bool {
        let engine = self.engine;
        let remade = self.remade.iter().flat_map(|own| &own.columns);

        self.types.iter().any(|ty| own.is(engine, ty.name()))
            || self
                .holders()
                .flat_map(|(.., columns)| columns)
                .chain(remade)
                .filter_map(|state| state.uses.as_ref())
                .any(|used| own.is(engine, used.name()))
    }

    /// The bit of each of `labels` of the enum `name`, and why they aren't
    /// certain, if they aren't: also if a column of it has other bits from an
    /// enum before it.
    ///
    /// A label added after a migration that can't be read may not have the next
    /// bit, but the labels that one added are missed as long as the database
    /// shows those the enum has.
    pub(super) fn label_bits<'l>(
        &self,
        name: Name<'_>,
        labels: impl IntoIterator<Item = &'l str> + Clone,
    ) -> (Vec<u32>, Option<BitDoubt>) {
        let own = self.bits.iter().find(|own| own.is(self.engine, name));
        let shown = match self.engine {
            Engine::Postgres => own.is_some_and(|own| !own.dropped),
            Engine::MySql => true,
            Engine::Sqlite => false,
        };
        let mut bits = match own {
            Some(own) if shown => own.bits.shown(),
            Some(own) => own.bits.clone(),
            None => LabelBits::new(labels.clone(), self.epoch),
        };

        for used in self
            .holders()
            .flat_map(|(.., columns)| columns)
            .filter_map(|state| state.uses.as_ref())
            .filter(|used| used.is_set_of(self.engine, name))
        {
            bits.join(&used.kept, labels.clone());
        }

        bits.of(labels)
    }

    pub(super) fn bits_of(&self, name: Name<'_>) -> Option<&LabelBits> {
        self.bits
            .iter()
            .find(|own| own.is(self.engine, name))
            .map(|own| &own.bits)
    }
}
