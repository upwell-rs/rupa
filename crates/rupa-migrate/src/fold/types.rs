//! Steps that create, change, rename and drop enum and composite types.
//! Every engine keeps them in the schema so far, since plans name them on
//! every engine; only PostgreSQL reports them.

use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::schema::{ColumnDef, ColumnType, SchemaOp, TypeChange, TypeRef, ValuePosition};

use super::names::Space;
use super::state::{ColumnState, Made, Named, TypeBody, TypeState, TypeUse, type_object};
use super::{FoldErrorKind, SchemaObject};
use crate::{DatabaseColumn, DatabaseColumnType, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn create_type(&mut self, by: &M, ty: &CustomType) -> Result<(), FoldErrorKind<M>> {
        let Some((name, _)) = SchemaOp::CreateType(*ty).custom_type() else {
            return Ok(());
        };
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
                    .map(|label| self.named(by, label))
                    .collect(),
            ),
        };

        self.fresh(existing.map(|at| &self.types[at].made), || {
            type_object(name)
        })?;

        if let Some(at) = existing {
            self.types.remove(at);
        }

        self.unbury(&type_object(name));
        self.types.push(TypeState {
            made: self.made(by),
            schema: name.schema.map(str::to_owned),
            name: name.name.to_owned(),
            body,
        });

        Ok(())
    }

    pub(super) fn alter_type(
        &mut self,
        by: &M,
        ty: TypeRef,
        change: &TypeChange,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.ty(ty)? else {
            return Ok(());
        };

        match *change {
            TypeChange::AddValue { value, position } => self.add_value(by, at, value, position),
            TypeChange::RenameValue { from, to } => self.rename_member(by, at, from, to),
            TypeChange::AddAttribute { name, ty } => {
                let state = self.column_state(by, &field_def(name, ty))?;

                self.fresh(self.member_made(at, name), || self.member_object(at, name))?;
                self.unbury(&self.member_object(at, name));

                if let TypeBody::Composite(fields) = &mut self.types[at].body {
                    fields.push(state);
                }

                Ok(())
            }
            TypeChange::RenameAttribute { from, to } => self.rename_member(by, at, from, to),
            TypeChange::DropAttribute { name } => {
                let object = self.member_object(at, name);

                if let Some(position) = self.resolve(self.member(at, name), || object.clone())? {
                    if let TypeBody::Composite(fields) = &mut self.types[at].body {
                        fields.remove(position);
                    }

                    self.bury(object, by, None);
                }

                Ok(())
            }
            TypeChange::AlterAttribute { name, ty } => {
                let state = self.column_state(by, &field_def(name, ty))?;
                let object = self.member_object(at, name);

                if let Some(position) = self.resolve(self.member(at, name), || object)?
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
        ty: TypeRef,
        to: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.ty(ty)? else {
            return Ok(());
        };
        let renamed = match ty.schema {
            Some(schema) => TypeRef::named(to).in_schema(schema),
            None => TypeRef::named(to),
        };
        let existing = self.find_type(renamed).filter(|&other| other != at);

        self.fresh(existing.map(|other| &self.types[other].made), || {
            type_object(renamed)
        })?;

        let engine = self.engine;

        for column in self.columns_mut() {
            if let Some(used) = &mut column.uses
                && used.schema.as_deref() == ty.schema
                && used.name == ty.name
            {
                to.clone_into(&mut used.name);
                retype(engine, &mut column.column, used);
            }
        }

        to.clone_into(&mut self.types[at].name);

        if let Some(other) = existing {
            self.types.remove(other);
        }

        self.unbury(&type_object(renamed));
        self.bury(type_object(ty), by, Some(to));

        Ok(())
    }

    /// Drops a type, refusing one that a column or field still uses.
    pub(super) fn drop_type(&mut self, by: &M, ty: TypeRef) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.ty(ty)? else {
            return Ok(());
        };
        let user = self.tables.iter().find_map(|table| {
            table
                .columns
                .iter()
                .find(|column| uses(column, ty))
                .map(|column| SchemaObject::Column {
                    table: table.name.clone(),
                    column: column.column.name.clone(),
                })
        });
        let user = user.or_else(|| {
            self.types.iter().find_map(|other| match &other.body {
                TypeBody::Composite(fields) => {
                    fields.iter().find(|field| uses(field, ty)).map(|field| {
                        SchemaObject::Attribute {
                            ty: other.name.clone(),
                            name: field.column.name.clone(),
                        }
                    })
                }
                TypeBody::Enum(_) => None,
            })
        });

        if let Some(user) = user {
            return Err(FoldErrorKind::InUse {
                object: type_object(ty),
                user,
            });
        }

        self.types.remove(at);
        self.bury(type_object(ty), by, None);

        Ok(())
    }

    fn add_value(
        &mut self,
        by: &M,
        at: usize,
        value: &str,
        position: ValuePosition,
    ) -> Result<(), FoldErrorKind<M>> {
        let index = match position {
            ValuePosition::Last => None,
            ValuePosition::Before(label) | ValuePosition::After(label) => {
                let object = self.member_object(at, label);
                let found = self.member(at, label);

                self.resolve(found, || object)?
                    .map(|found| found + usize::from(matches!(position, ValuePosition::After(_))))
            }
            _ => return self.unreadable(),
        };
        let label = self.named(by, value);

        self.fresh(self.member_made(at, value), || {
            self.member_object(at, value)
        })?;

        self.unbury(&self.member_object(at, value));

        if let TypeBody::Enum(labels) = &mut self.types[at].body {
            let index = index.unwrap_or(labels.len());

            labels.insert(index, label);
        }

        Ok(())
    }

    /// Renames a label of an enum or a field of a composite.
    fn rename_member(
        &mut self,
        by: &M,
        at: usize,
        from: &str,
        to: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let object = self.member_object(at, from);
        let Some(position) = self.resolve(self.member(at, from), || object.clone())? else {
            return Ok(());
        };
        let existing = self.member(at, to).filter(|&other| other != position);

        self.fresh(existing.and_then(|_| self.member_made(at, to)), || {
            self.member_object(at, to)
        })?;

        match &mut self.types[at].body {
            TypeBody::Enum(labels) => to.clone_into(&mut labels[position].name),
            TypeBody::Composite(fields) => to.clone_into(&mut fields[position].column.name),
        }

        self.unbury(&self.member_object(at, to));
        self.bury(object, by, Some(to));

        Ok(())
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

    /// The label or field `name` of the type `at`.
    fn member_object(&self, at: usize, name: &str) -> SchemaObject {
        let ty = self.types[at].name.clone();
        let name = name.to_owned();

        match self.types[at].body {
            TypeBody::Enum(_) => SchemaObject::Label { ty, label: name },
            TypeBody::Composite(_) => SchemaObject::Attribute { ty, name },
        }
    }

    fn named(&self, by: &M, name: &str) -> Named<M> {
        Named {
            made: self.made(by),
            name: name.to_owned(),
        }
    }

    /// Every column of every table and every field of every composite.
    fn columns_mut(&mut self) -> impl Iterator<Item = &mut ColumnState<M>> {
        let columns = self.tables.iter_mut().flat_map(|table| &mut table.columns);
        let fields = self.types.iter_mut().flat_map(|ty| match &mut ty.body {
            TypeBody::Composite(fields) => fields.as_mut_slice(),
            TypeBody::Enum(_) => &mut [],
        });

        columns.chain(fields)
    }
}

/// A field of a composite type, which admits `NULL`.
fn field_def(name: &'static str, ty: ColumnType) -> ColumnDef {
    ColumnDef {
        nullable: true,
        ..ColumnDef::new(name, ty)
    }
}

/// Whether `column` is of the type `ty`, or holds an array of it.
fn uses<M>(column: &ColumnState<M>, ty: TypeRef) -> bool {
    column
        .uses
        .as_ref()
        .is_some_and(|used| used.schema.as_deref() == ty.schema && used.name == ty.name)
}

/// Points `column` at the type `used` names, after it was renamed. Only
/// PostgreSQL declares the column with the type's name.
fn retype(engine: Engine, column: &mut DatabaseColumn, used: &TypeUse) {
    let ty = match &mut column.ty {
        DatabaseColumnType::Array(element) => element.as_mut(),
        ty => ty,
    };

    if let DatabaseColumnType::Named { name, .. } = ty {
        name.clone_from(&used.name);
    }

    if engine == Engine::Postgres {
        column.declared = used.spelling();
    }
}
