//! Steps that create, change, rename and drop enum and composite types.
//! Only PostgreSQL has such types. The others know an enum by its labels in
//! the columns of it, so its steps are folded there too, and a composite's
//! change nothing.

use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::schema::{ColumnDef, ColumnType, SchemaOp, TypeChange, TypeRef, ValuePosition};

use super::names::{Name, Qualified, Space};
use super::parts::{ColumnState, Form, LabelState, Made, TypeBody, TypeState, retype};
use super::state::{Scope, Unknown};
use super::{FoldErrorKind, Graves, Mode, SchemaObject};
use crate::Engine;

impl<M: Clone> super::Context<M> {
    pub(super) fn create_type(&mut self, by: &M, ty: &CustomType) -> Result<(), FoldErrorKind<M>> {
        let Some((created, _)) = SchemaOp::CreateType(*ty).custom_type() else {
            return Ok(());
        };
        let name = Name::from(created);
        let existing = self.find_type(name);
        let body = match ty.kind {
            CustomKind::Composite { fields } => TypeBody::Composite(
                fields
                    .iter()
                    .map(|field| self.column_state(by, &field_def(field.name, field.column_type)))
                    .collect::<Result<_, _>>()?,
            ),
            _ => TypeBody::Enum(
                ty.labels()
                    .iter()
                    .map(|label| self.label(by, label))
                    .collect(),
            ),
        };

        self.touch(name);
        self.fresh(
            existing.map(|at| &self.types[at].made),
            Scope::Database,
            name,
        )?;

        if let Some(at) = existing {
            self.types.remove(at);
        }

        self.unbury(Scope::Database, name);
        self.types.push(TypeState {
            made: self.made(by),
            ty: name.into(),
            body,
            graves: Graves::new(),
        });

        Ok(())
    }

    pub(super) fn alter_type(
        &mut self,
        by: &M,
        ty: TypeRef,
        change: &TypeChange,
    ) -> Result<(), FoldErrorKind<M>> {
        let known = Qualified::from(self.known_as(ty.into()));
        let name = known.ty();

        if self.mode == Mode::Check && self.may_miss(name, change) {
            self.note(Unknown::Columns(ty));
        }

        if let Some(at) = self.ty(name)? {
            self.alter_known(by, at, change)?;
        }

        self.relabel(&known, change)
    }

    /// Changes the type `at`, which a step made.
    fn alter_known(
        &mut self,
        by: &M,
        at: usize,
        change: &TypeChange,
    ) -> Result<(), FoldErrorKind<M>> {
        match *change {
            TypeChange::AddValue { value, position } => self.add_value(by, at, value, position),
            TypeChange::RenameValue { from, to } => self.rename_member(by, at, from, to),
            TypeChange::AddAttribute { name, ty } => {
                let state = self.column_state(by, &field_def(name, ty))?;

                self.make_member(at, name)?;

                if let TypeBody::Composite(fields) = &mut self.types[at].body {
                    fields.push(state);
                }

                Ok(())
            }
            TypeChange::RenameAttribute { from, to } => self.rename_member(by, at, from, to),
            TypeChange::DropAttribute { name } => {
                if let Some(position) = self.used_member(at, name)? {
                    if let TypeBody::Composite(fields) = &mut self.types[at].body {
                        fields.remove(position);
                    }

                    self.bury(
                        Scope::Type(at),
                        self.member_name(at, name),
                        self.end(by, None),
                    );
                }

                Ok(())
            }
            TypeChange::AlterAttribute { name, ty } => {
                let state = self.column_state(by, &field_def(name, ty))?;

                if let Some(position) = self.used_member(at, name)?
                    && let TypeBody::Composite(fields) = &mut self.types[at].body
                {
                    fields[position].column = state.column;
                    fields[position].uses = state.uses;
                }

                Ok(())
            }
            _ => self.unreadable(),
        }
    }

    pub(super) fn rename_type(
        &mut self,
        by: &M,
        ty: Name<'_>,
        to: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let known = Qualified::from(self.known_as(ty));
        let ty = known.ty();
        let at = self.ty(ty)?;
        let engine = self.engine;
        let renamed = Name { name: to, ..ty };
        let existing = self.find_type(renamed).filter(|&other| Some(other) != at);

        self.touch(renamed);
        self.fresh(
            existing.map(|other| &self.types[other].made),
            Scope::Database,
            renamed,
        )?;

        for column in self.columns_mut() {
            if let Some(used) = column.uses.as_mut().filter(|used| used.ty == known) {
                used.ty = renamed.into();
                retype(&mut column.column.ty, &used.ty);

                if engine == Engine::Postgres && used.form != Form::Set {
                    column.column.declared = used.spelling();
                }
            }
        }

        let Some(at) = at else {
            if let Some(other) = existing {
                self.types.remove(other);
            }

            self.bury(Scope::Database, renamed, None);

            return Ok(());
        };

        self.types[at].ty = renamed.into();

        if let Some(other) = existing {
            self.types.remove(other);
        }

        self.unbury(Scope::Database, renamed);
        self.bury(Scope::Database, ty, self.end(by, Some(to)));

        Ok(())
    }

    /// Drops a type, refusing one that a column or field certainly still
    /// uses. Without types of one's own nothing else refuses it, so there it
    /// is checked for a type no step made too.
    pub(super) fn drop_type(&mut self, by: &M, ty: Name<'_>) -> Result<(), FoldErrorKind<M>> {
        let known = Qualified::from(self.known_as(ty));
        let ty = known.ty();
        let at = self.ty(ty)?;
        let typeless = self.engine != Engine::Postgres;

        if let Some(user) = self.type_user(&known).filter(|_| typeless || at.is_some()) {
            return Err(FoldErrorKind::InUse {
                object: self.object(Scope::Database, ty),
                user,
            });
        }

        if typeless {
            self.forget_users(&known);
        }

        if let Some(at) = at {
            self.types.remove(at);
            self.bury(Scope::Database, ty, self.end(by, None));
        }

        Ok(())
    }

    /// A column or field that certainly is of the type `ty`.
    fn type_user(&self, ty: &Qualified) -> Option<SchemaObject> {
        let user = |columns: &[ColumnState<M>]| {
            columns
                .iter()
                .filter(|column| column.made.certain(self.epoch))
                .find(|column| {
                    column
                        .uses
                        .as_ref()
                        .is_some_and(|used| used.ty == *ty && used.form != Form::Set)
                })
                .map(|column| column.column.name.clone())
        };
        let column = self.tables.iter().find_map(|table| {
            user(&table.columns).map(|column| SchemaObject::Column {
                table: table.name.clone(),
                column,
            })
        });

        column.or_else(|| {
            self.types.iter().find_map(|other| match &other.body {
                TypeBody::Composite(fields) => user(fields).map(|name| SchemaObject::Attribute {
                    ty: other.ty.name.clone(),
                    name,
                }),
                TypeBody::Enum(_) => None,
            })
        })
    }

    fn add_value(
        &mut self,
        by: &M,
        at: usize,
        value: &str,
        position: ValuePosition,
    ) -> Result<(), FoldErrorKind<M>> {
        let beside = match position {
            ValuePosition::Last => None,
            ValuePosition::Before(label) | ValuePosition::After(label) => {
                self.used_member(at, label)?;

                Some((
                    label,
                    usize::from(matches!(position, ValuePosition::After(_))),
                ))
            }
            _ => return self.unreadable(),
        };
        let label = self.label(by, value);

        self.make_member(at, value)?;

        let index = beside.and_then(|(label, after)| Some(self.member(at, label)? + after));

        if let TypeBody::Enum(labels) = &mut self.types[at].body {
            let index = index.unwrap_or(labels.len());

            labels.insert(index, label);
        }

        Ok(())
    }

    /// Renames a label of an enum or a field of a composite. A label can't
    /// take the name it has, which PostgreSQL refuses.
    fn rename_member(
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
            TypeBody::Composite(fields) => to.clone_into(&mut fields[position].column.name),
        }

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
            }
        }

        self.unbury(scope, member);

        Ok(())
    }

    /// The position of the label or field `name` a step uses.
    fn used_member(&mut self, at: usize, name: &str) -> Result<Option<usize>, FoldErrorKind<M>> {
        self.resolve(
            self.member(at, name),
            Scope::Type(at),
            self.member_name(at, name),
        )
    }

    /// The position of the label or field `name` of the type `at`.
    fn member(&self, at: usize, name: &str) -> Option<usize> {
        match &self.types[at].body {
            TypeBody::Enum(labels) => labels
                .iter()
                .position(|label| self.same(Space::Label, &label.name, name)),
            TypeBody::Composite(fields) => fields
                .iter()
                .position(|field| self.same(Space::Column, &field.column.name, name)),
        }
    }

    /// Who made the label or field `name` of the type `at`.
    fn member_made(&self, at: usize, name: &str) -> Option<&Made<M>> {
        let position = self.member(at, name)?;

        Some(match &self.types[at].body {
            TypeBody::Enum(labels) => &labels[position].made,
            TypeBody::Composite(fields) => &fields[position].made,
        })
    }

    /// `name` as the name of a label or field of the type `at`.
    fn member_name<'n>(&self, at: usize, name: &'n str) -> Name<'n> {
        let space = match self.types[at].body {
            TypeBody::Enum(_) => Space::Label,
            TypeBody::Composite(_) => Space::Column,
        };

        Name::member(space, name)
    }

    fn label(&self, by: &M, name: &str) -> LabelState<M> {
        LabelState {
            made: self.made(by),
            name: name.to_owned(),
        }
    }
}

/// A field of a composite type, which admits `NULL`.
fn field_def(name: &'static str, ty: ColumnType) -> ColumnDef {
    ColumnDef {
        nullable: true,
        ..ColumnDef::new(name, ty)
    }
}
