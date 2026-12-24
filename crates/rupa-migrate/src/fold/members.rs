//! Steps on the labels of an enum and the fields of a composite type.

use rupa_core::schema::{ColumnDef, ColumnType};

use super::FoldErrorKind;
use super::labels::Place;
use super::names::{Name, Space};
use super::parts::{ColumnState, LabelState, Made, TypeBody};
use super::state::Scope;

impl<M: Clone> super::Context<M> {
    /// Adds the label `value` to the enum `at`.
    pub(super) fn add_value(
        &mut self,
        by: &M,
        at: usize,
        value: &str,
        place: Place<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        let beside = match place {
            Place::Last => None,
            Place::Before(label) => Some((label, 0)),
            Place::After(label) => Some((label, 1)),
        };
        let label = self.label(by, value);

        if let Some((beside, _)) = beside {
            self.used_member(at, beside)?;
        }

        self.make_member(at, value)?;

        let index = beside.and_then(|(label, after)| Some(self.member(at, label)? + after));

        if let TypeBody::Enum(labels) = &mut self.types[at].body {
            let index = index.unwrap_or(labels.len());

            labels.insert(index, label);
        }

        Ok(())
    }

    /// Adds the field `state` to the composite type `at`.
    pub(super) fn add_field(
        &mut self,
        at: usize,
        state: ColumnState<M>,
    ) -> Result<(), FoldErrorKind<M>> {
        self.make_member(at, &state.column.name)?;

        if let TypeBody::Composite(fields) = &mut self.types[at].body {
            fields.push(state);
        }

        Ok(())
    }

    pub(super) fn drop_field(
        &mut self,
        by: &M,
        at: usize,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(position) = self.used_member(at, name)? else {
            return Ok(());
        };

        if let TypeBody::Composite(fields) = &mut self.types[at].body {
            fields.remove(position);
        }

        self.marks
            .drop_member(self.engine, self.types[at].name(), name);

        self.bury(
            Scope::Type(at),
            self.member_name(at, name),
            self.end(by, None),
        );

        Ok(())
    }

    /// Gives the field `state` names of the composite type `at` the type of
    /// `state`.
    pub(super) fn retype_field(
        &mut self,
        at: usize,
        state: ColumnState<M>,
    ) -> Result<(), FoldErrorKind<M>> {
        if let Some(position) = self.used_member(at, &state.column.name)?
            && let TypeBody::Composite(fields) = &mut self.types[at].body
        {
            let field = &mut fields[position];

            field.column.declared = state.column.declared;
            field.column.ty = state.column.ty;
            field.uses = state.uses;
        }

        Ok(())
    }

    /// Renames a label of an enum or a field of a composite. A label can't
    /// take the name it has, which PostgreSQL refuses.
    pub(super) fn rename_member(
        &mut self,
        by: &M,
        at: usize,
        from: &str,
        to: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let position = self.used_member(at, from)?;

        if from == to && matches!(self.types[at].body, TypeBody::Enum(_)) {
            return self.fresh(
                self.member_made(at, to),
                Scope::Type(at),
                self.member_name(at, to),
            );
        }

        if position.is_none_or(|position| self.member(at, to) != Some(position)) {
            self.make_member(at, to)?;
        }

        let Some(position) = position.and_then(|_| self.member(at, from)) else {
            self.bury(Scope::Type(at), self.member_name(at, to), None);

            return Ok(());
        };

        match &mut self.types[at].body {
            TypeBody::Enum(labels) => to.clone_into(&mut labels[position].name),
            body => body.fields_mut()[position].rename(to),
        }

        self.marks
            .rename_member(self.engine, self.types[at].name(), from, to);

        self.bury(
            Scope::Type(at),
            self.member_name(at, from),
            self.end(by, Some(to)),
        );

        Ok(())
    }

    /// Makes room for a new label or field `name` of the type `at`,
    /// refusing it while a certain step's lives.
    fn make_member(&mut self, at: usize, name: &str) -> Result<(), FoldErrorKind<M>> {
        let scope = Scope::Type(at);
        let member = self.member_name(at, name);

        self.fresh(self.member_made(at, name), scope, member)?;

        if let Some(position) = self.member(at, name) {
            match &mut self.types[at].body {
                TypeBody::Enum(labels) => drop(labels.remove(position)),
                TypeBody::Composite(fields) => drop(fields.remove(position)),
                TypeBody::Domain(_) | TypeBody::Other => {}
            }
        }

        self.unbury(scope, member);

        Ok(())
    }

    /// The position of the label or field `name` a step uses.
    pub(super) fn used_member(
        &mut self,
        at: usize,
        name: &str,
    ) -> Result<Option<usize>, FoldErrorKind<M>> {
        self.resolve(
            self.member(at, name),
            Scope::Type(at),
            self.member_name(at, name),
        )
    }

    /// The position of the label or field `name` of the type `at`. A domain
    /// has neither.
    pub(super) fn member(&self, at: usize, name: &str) -> Option<usize> {
        match &self.types[at].body {
            TypeBody::Enum(labels) => labels
                .iter()
                .position(|label| self.same(Space::Label, &label.name, name)),
            TypeBody::Composite(fields) => fields
                .iter()
                .position(|field| self.same(Space::Column, &field.column.name, name)),
            TypeBody::Domain(_) | TypeBody::Other => None,
        }
    }

    /// Who made the label or field `name` of the type `at`.
    fn member_made(&self, at: usize, name: &str) -> Option<&Made<M>> {
        let position = self.member(at, name)?;

        Some(match &self.types[at].body {
            TypeBody::Enum(labels) => &labels[position].made,
            body => &body.fields()[position].made,
        })
    }

    /// `name` as the name of a label or field of the type `at`.
    fn member_name<'n>(&self, at: usize, name: &'n str) -> Name<'n> {
        let space = match self.types[at].body {
            TypeBody::Enum(_) => Space::Label,
            _ => Space::Column,
        };

        Name::member(space, name)
    }

    /// An enum of `labels`, which `by` makes.
    pub(super) fn enum_of(
        &self,
        by: &M,
        labels: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> TypeBody<M> {
        TypeBody::Enum(
            labels
                .into_iter()
                .map(|label| self.label(by, label.as_ref()))
                .collect(),
        )
    }

    fn label(&self, by: &M, name: &str) -> LabelState<M> {
        LabelState {
            made: self.made(by),
            name: name.to_owned(),
        }
    }
}

/// A field of a composite type, which admits `NULL`.
pub(super) fn field_def(name: &'static str, ty: ColumnType) -> ColumnDef {
    ColumnDef {
        nullable: true,
        ..ColumnDef::new(name, ty)
    }
}
