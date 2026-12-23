//! What a step makes uncertain: everything, when rupa can't read it, or
//! what it may have changed under another name.
//!
//! `users` and `public.users` are one table if the search path finds the
//! first in `public`, and two otherwise. The fold doesn't know the path, so
//! when checking, a step on one of them leaves the other uncertain: it may
//! have been changed, dropped or made too, and nothing about it is refused.

use super::names::{Name, Qualified, Space};
use super::parts::{ColumnState, Form, Made, TableState, TypeBody, TypeState, TypeUse};
use super::{Context, FoldErrorKind, Mode};
use crate::Engine;

impl<M: Clone> Context<M> {
    /// Something a step can't read changed whatever it may have: from here
    /// on nothing known so far is certain.
    pub(crate) fn uncertain(&mut self) {
        self.forget_gone();
        self.move_rows(None);
        self.epoch += 1;
    }

    /// A step rupa can't read: refused when building a schema, and making
    /// everything uncertain when checking.
    pub(super) fn unreadable(&mut self) -> Result<(), FoldErrorKind<M>> {
        if self.mode == Mode::Fold {
            return Err(FoldErrorKind::Unreadable);
        }

        self.uncertain();

        Ok(())
    }

    /// Whether something known under another name may be what `name` names.
    /// Never when building a schema, which tells the two apart.
    pub(super) fn aliased(&self, name: Name<'_>) -> bool {
        let near = |other: Name<'_>| name.may_be(self.engine, other);

        self.mode == Mode::Check
            && (self.graves.names().any(near)
                || match name.space {
                    Space::Table => self.tables.iter().any(|table| near(table.name())),
                    Space::Type => self.types.iter().any(|ty| near(ty.name())),
                    _ => self.tables.iter().any(|table| {
                        self.engine != Engine::MySql
                            && table
                                .indexes
                                .iter()
                                .any(|index| near(table.index_name(&index.index.name)))
                    }),
                })
    }

    /// Makes whatever a step on `name` may have changed under another name
    /// uncertain, and for a type the columns of it, whether or not a step
    /// made the type itself.
    pub(super) fn touch(&mut self, name: Name<'_>) {
        let engine = self.engine;
        let near = |other: Name<'_>| name.may_be(engine, other);
        let aliased = self.aliased(name);

        if self.mode == Mode::Check && name.space == Space::Type {
            for column in self.columns_mut() {
                let used = column
                    .uses
                    .as_ref()
                    .filter(|used| used.form != Form::Set)
                    .map(TypeUse::name);

                if used.is_some_and(|used| near(used) || (aliased && used.is(engine, name))) {
                    column.made.doubt();
                }
            }
        }

        if !aliased {
            return;
        }

        self.graves.doubt(near);
        self.graves.bury(engine, name, None);

        for table in &mut self.tables {
            let schema = table.schema.as_deref();

            for index in &mut table.indexes {
                if near(Name {
                    space: Space::Index,
                    schema,
                    name: &index.index.name,
                }) {
                    index.made.doubt();
                }
            }

            if near(table.name()) {
                table.doubt();
            }
        }

        for ty in &mut self.types {
            if near(ty.name()) {
                ty.doubt();
            }
        }
    }

    /// Every column of every table, also of one that is made again, and every
    /// field of every composite.
    pub(super) fn columns_mut(&mut self) -> impl Iterator<Item = &mut ColumnState<M>> {
        let columns = self.tables.iter_mut().flat_map(|table| &mut table.columns);
        let strays = self
            .strays
            .iter_mut()
            .chain(&mut self.remade)
            .flat_map(|table| &mut table.columns);
        let fields = self.types.iter_mut().flat_map(|ty| ty.body.fields_mut());

        columns.chain(strays).chain(fields)
    }
}

impl<M> Context<M> {
    /// The columns of every table, as [`holders`](Self::holders) gives them.
    pub(super) fn holders_mut(
        &mut self,
    ) -> impl Iterator<Item = (Qualified, &mut Vec<ColumnState<M>>)> {
        let tables = self
            .tables
            .iter_mut()
            .map(|own| (Qualified::from(own.name()), &mut own.columns));
        let strays = self
            .strays
            .iter_mut()
            .map(|own| (own.table.clone(), &mut own.columns));

        tables.chain(strays)
    }
}

impl<M> Made<M> {
    /// Whether what was made is certainly still there in `epoch`.
    pub(super) const fn certain(&self, epoch: u32) -> bool {
        self.since == epoch
    }

    /// Makes it uncertain for good.
    pub(super) const fn doubt(&mut self) {
        self.since = u32::MAX;
    }
}

impl<M> TableState<M> {
    /// Makes the table and all it has uncertain.
    pub(super) fn doubt(&mut self) {
        self.marks_mut().for_each(Made::doubt);
        self.graves.partial = true;
        self.graves.doubt(|_| true);
    }
}

impl<M> TableState<M> {
    /// Who made the table, and each thing it has.
    pub(super) fn marks_mut(&mut self) -> impl Iterator<Item = &mut Made<M>> {
        let columns = self.columns.iter_mut().map(|column| &mut column.made);
        let constraints = self.constraints.iter_mut().map(|c| &mut c.made);
        let foreign_keys = self.foreign_keys.iter_mut().map(|key| &mut key.made);
        let indexes = self.indexes.iter_mut().map(|index| &mut index.made);

        columns
            .chain(constraints)
            .chain(foreign_keys)
            .chain(indexes)
            .chain([&mut self.made])
    }
}

impl<M> TypeState<M> {
    /// Makes the type and all it has uncertain.
    pub(super) fn doubt(&mut self) {
        if let TypeBody::Enum(labels) = &mut self.body {
            labels.iter_mut().for_each(|label| label.made.doubt());
        }

        for field in self.body.fields_mut() {
            field.made.doubt();
        }

        self.made.doubt();
        self.graves.partial = true;
        self.graves.doubt(|_| true);
    }
}
