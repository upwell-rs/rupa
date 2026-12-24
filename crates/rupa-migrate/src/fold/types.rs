//! Steps that create, rename and drop types. Only PostgreSQL has such types.
//! The others know an enum by its labels in the columns of it, so its steps
//! are folded there too, and a composite's change nothing.

use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::schema::{SchemaOp, TypeChange, TypeRef};

use super::labels::LabelChange;
use super::members::field_def;
use super::names::{Name, Qualified};
use super::parts::{ColumnState, Form, Origin, TypeBody, TypeState, retype};
use super::state::{Scope, Unknown};
use super::{FoldErrorKind, Graves, Mode, SchemaObject};
use crate::Engine;

/// What dropping a type does to what uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drops {
    /// The type can't go while something uses it.
    Alone,
    /// Whatever uses it goes along.
    Cascade,
}

/// Which of what uses a type is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Users {
    /// Only what certainly is there.
    Certain,
    /// Whatever may be.
    Any,
}

/// What uses a type.
#[derive(Debug, Clone, PartialEq, Eq)]
enum User {
    Column { table: Qualified, column: String },
    Field { ty: Qualified, field: String },
    Domain(Qualified),
}

impl User {
    fn object(self) -> SchemaObject {
        match self {
            Self::Column { table, column } => SchemaObject::Column {
                table: table.name,
                column,
            },
            Self::Field { ty, field } => SchemaObject::Attribute {
                ty: ty.name,
                name: field,
            },
            Self::Domain(Qualified { schema, name }) => SchemaObject::Type { schema, name },
        }
    }
}

impl<M: Clone> super::Context<M> {
    pub(super) fn create_type(&mut self, by: &M, ty: &CustomType) -> Result<(), FoldErrorKind<M>> {
        let Some((created, _)) = SchemaOp::CreateType(*ty).custom_type() else {
            return Ok(());
        };
        let body = match ty.kind {
            CustomKind::Composite { fields } => TypeBody::Composite(
                fields
                    .iter()
                    .map(|field| self.column_state(by, &field_def(field.name, field.column_type)))
                    .collect::<Result<_, _>>()?,
            ),
            _ => self.enum_of(by, ty.labels()),
        };
        let name = self.canonical(created.into());

        self.make_type(by, name, body, None)?;
        self.hear_bits(name, ty);

        Ok(())
    }

    /// Makes the type `name` of `body`. PostgreSQL lets a base type that was
    /// only announced be made again.
    pub(super) fn make_type(
        &mut self,
        by: &M,
        name: Name<'_>,
        body: TypeBody<M>,
        docs: Option<String>,
    ) -> Result<(), FoldErrorKind<M>> {
        let existing = self.find_type(name);
        let announced = existing.filter(|&at| !matches!(self.types[at].body, TypeBody::Other));

        self.touch(name);
        self.fresh(
            announced.map(|at| &self.types[at].made),
            Scope::Database,
            name,
        )?;

        if let Some(at) = existing {
            self.types.remove(at);
        }

        self.marks.forget(self.engine, name);
        self.unbury(Scope::Database, name);
        self.number_labels(name, &body);
        self.types.push(TypeState {
            made: self.made(by),
            ty: name.into(),
            body,
            comment: None,
            docs,
            not_null: None,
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
        let known = self.type_name(ty);
        let name = known.ty();

        if let Some(change) = LabelChange::planned(change) {
            if self.mode == Mode::Check && self.may_miss(name, change) {
                self.note(Unknown::Columns(ty));
            }

            return self.change_labels(by, name, change);
        }

        let Some(at) = self.ty(name)? else {
            return Ok(());
        };

        match *change {
            TypeChange::AddAttribute { name, ty } => {
                let state = self.column_state(by, &field_def(name, ty))?;

                self.add_field(at, state)
            }
            TypeChange::RenameAttribute { from, to } => self.rename_member(by, at, from, to),
            TypeChange::DropAttribute { name } => self.drop_field(by, at, name),
            TypeChange::AlterAttribute { name, ty } => {
                let state = self.column_state(by, &field_def(name, ty))?;

                self.retype_field(at, state)
            }
            _ => self.unreadable(),
        }
    }

    /// Changes the labels of the enum `name`, and of the columns of it.
    pub(super) fn change_labels(
        &mut self,
        by: &M,
        name: Name<'_>,
        change: LabelChange<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        if let Some(at) = self.ty(name)? {
            match change {
                LabelChange::Add { label, place } => self.add_value(by, at, label, place)?,
                LabelChange::Rename { from, to } => self.rename_member(by, at, from, to)?,
            }
        }

        if let LabelChange::Rename { from, to } = change {
            self.marks.rename_member(self.engine, name, from, to);
        }

        self.change_bits(name, change);
        self.relabel(&name.into(), change)
    }

    /// Renames the type `ty`, or moves it to another schema.
    pub(super) fn rename_type(
        &mut self,
        by: &M,
        ty: Name<'_>,
        renamed: Name<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        let at = self.ty(ty)?;
        let engine = self.engine;
        let existing = self.find_type(renamed).filter(|&other| Some(other) != at);

        self.touch(renamed);
        self.fresh(
            existing.map(|other| &self.types[other].made),
            Scope::Database,
            renamed,
        )?;

        self.reader.renamed(engine, self.mode, ty, renamed);
        self.rename_bits(ty, renamed);
        self.marks.rename(engine, ty, renamed);

        for column in self.columns_mut() {
            if let Some(used) = column.uses.as_mut().filter(|used| used.is_of(engine, ty)) {
                used.ty = renamed.into();
                retype(&mut column.column.ty, &used.ty);

                if engine == Engine::Postgres && used.form != Form::Set {
                    column.column.declared = used.spelling();
                }
            }
        }

        for used in &mut self.missed {
            if used.name().is(engine, ty) {
                used.ty = renamed.into();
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

        if let TypeBody::Domain(base) = &mut self.types[at].body {
            base.rename(renamed.name);
        }

        if let Some(other) = existing {
            self.types.remove(other);
        }

        self.unbury(Scope::Database, renamed);
        self.bury(Scope::Database, ty, self.moved(by, ty, renamed));

        Ok(())
    }

    /// Drops the types `dropped` together, refusing one that something else
    /// certainly still uses unless that goes along. Without types of one's
    /// own nothing else refuses it, so there it is checked for a type no step
    /// made too.
    pub(super) fn drop_types(
        &mut self,
        by: &M,
        dropped: &[Qualified],
        drops: Drops,
    ) -> Result<(), FoldErrorKind<M>> {
        let typeless = self.engine != Engine::Postgres;

        for ty in dropped {
            let known = self.ty(ty.ty())?.is_some();

            if drops == Drops::Cascade {
                self.drop_users(by, ty, dropped)?;
            } else if let Some(user) = self
                .users(ty, dropped, Users::Certain)
                .next()
                .map(User::object)
                .or_else(|| self.writes_type(ty))
                .filter(|_| typeless || known)
            {
                return Err(FoldErrorKind::InUse {
                    object: self.object(Scope::Database, ty.ty()),
                    user,
                });
            }
        }

        for ty in dropped {
            self.marks.forget(self.engine, ty.ty());

            if typeless {
                self.forget_users(ty);
            } else {
                self.drop_bits(ty.ty());
            }

            if let Some(at) = self.find_type(ty.ty()) {
                self.types.remove(at);
                self.bury(Scope::Database, ty.ty(), self.end(by, None));
            }
        }

        Ok(())
    }

    /// Drops the columns, fields and domains of the type `ty`.
    fn drop_users(
        &mut self,
        by: &M,
        ty: &Qualified,
        dropped: &[Qualified],
    ) -> Result<(), FoldErrorKind<M>> {
        let users: Vec<_> = self.users(ty, dropped, Users::Any).collect();

        for user in users {
            match user {
                User::Column { table, column } => self.take_column(by, table.table(), &column)?,
                User::Field { ty, field } => {
                    if let Some(at) = self.find_type(ty.ty()) {
                        self.drop_field(by, at, &field)?;
                    }
                }
                User::Domain(domain) => self.drop_types(by, &[domain], Drops::Cascade)?,
            }
        }

        Ok(())
    }

    /// What is of the type `ty`, apart from the types `except`, as `users`
    /// picks it.
    fn users<'a>(
        &'a self,
        ty: &'a Qualified,
        except: &'a [Qualified],
        users: Users,
    ) -> impl Iterator<Item = User> + 'a {
        let epoch = self.epoch;
        let uses = move |column: &&ColumnState<M>| {
            let certain = column.made.certain(epoch) && column.origin != Origin::Covered;

            (users == Users::Any || certain)
                && column
                    .uses
                    .as_ref()
                    .is_some_and(|used| used.ty == *ty && used.form != Form::Set)
        };
        let columns = self.tables.iter().flat_map(move |table| {
            table
                .columns
                .iter()
                .filter(uses)
                .map(|column| User::Column {
                    table: table.name().into(),
                    column: column.column.name.clone(),
                })
        });
        let types = self
            .types
            .iter()
            .filter(|other| !except.contains(&other.ty))
            .flat_map(move |other| {
                other.body.fields().iter().filter(uses).map(move |field| {
                    let ty = other.ty.clone();

                    match other.body {
                        TypeBody::Domain(_) => User::Domain(ty),
                        _ => User::Field {
                            ty,
                            field: field.column.name.clone(),
                        },
                    }
                })
            });

        columns.chain(types)
    }
}
