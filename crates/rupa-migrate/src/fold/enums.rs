//! What enum steps do to the columns of the enum where the engine has no
//! types of one's own: MySQL's columns list the labels themselves, and
//! SQLite's keep them as text.

use rupa_core::schema::{ColumnDef, SchemaOp, TypeChange, TypeRef, ValuePosition};

use super::names::Name;
use super::state::{ColumnState, Form, TypeBody};
use super::{Context, FoldErrorKind, Mode, spell};
use crate::enums::{EnumChange, EnumColumn, EnumColumnError};
use crate::{Engine, ValidationError};

impl<M: Clone> Context<M> {
    /// The labels the enum `ty` has by now, if a step made it.
    pub(crate) fn labels(&self, ty: TypeRef) -> Option<Vec<&'static str>> {
        let at = self.find_type(self.known_as(ty).into())?;

        match &self.types[at].body {
            TypeBody::Enum(labels) => Some(labels.iter().map(|label| label.name).collect()),
            TypeBody::Composite(_) => None,
        }
    }

    /// The name the steps so far know `ty` by. Without types of one's own no
    /// search path tells `status` from `public.status`, so when checking, a
    /// step on one means the other if that is the only one there is.
    pub(super) fn known_as(&self, ty: TypeRef) -> TypeRef {
        if self.engine == Engine::Postgres || self.mode == Mode::Fold {
            return ty;
        }

        let columns = self.tables.iter().map(|table| &table.columns);
        let known = columns
            .chain(self.strays.iter().map(|stray| &stray.columns))
            .flatten()
            .filter_map(|column| Some(column.uses.as_ref()?.ty))
            .chain(self.types.iter().map(|own| own.ty));
        let mut near = None;

        for own in known {
            if own == ty {
                return ty;
            }

            if Name::from(own).may_be(self.engine, ty.into()) {
                if near.is_some_and(|near| near != own) {
                    return ty;
                }

                near = Some(own);
            }
        }

        near.unwrap_or(ty)
    }

    /// Makes `change` to the labels of each column of the enum `ty`. A
    /// column that can't take it keeps its labels: they aren't what the
    /// steps say, which is refused once the step runs.
    pub(super) fn relabel(
        &mut self,
        ty: TypeRef,
        change: &TypeChange,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;

        for state in self.columns_mut() {
            let Some(used) = state.uses.as_mut().filter(|used| used.ty == ty) else {
                continue;
            };
            let Ok(labels) = changed(&used.labels, change) else {
                continue;
            };

            used.labels = labels;

            if engine == Engine::MySql {
                let def = ColumnDef::new(used.column, used.written);

                state.column.declared = spell::declared(engine, &def, Some(used))?;
                state.column.ty = spell::column_type(engine, used.written, Some(used));
            }
        }

        Ok(())
    }

    /// Forgets which columns are of the enum `ty`, which is dropped. A set
    /// outlives it, as on PostgreSQL.
    pub(super) fn forget_users(&mut self, ty: TypeRef) {
        for state in self.columns_mut() {
            state
                .uses
                .take_if(|used| used.ty == ty && used.form != Form::Set);
        }
    }

    /// What `op` changes in the columns of an enum on an engine without
    /// types of one's own; `None` for any other step.
    ///
    /// # Errors
    ///
    /// A column that can't take the change: it lacks the label the step
    /// names, or can't hold the new one.
    pub(crate) fn enum_change(&self, op: &SchemaOp) -> Result<Option<EnumChange>, ValidationError> {
        let SchemaOp::AlterType {
            ty,
            change: change @ (TypeChange::AddValue { .. } | TypeChange::RenameValue { .. }),
        } = op
        else {
            return Ok(None);
        };

        if self.engine == Engine::Postgres {
            return Ok(None);
        }

        let ty = self.known_as(*ty);
        let mut columns = Vec::new();

        for table in &self.tables {
            for state in &table.columns {
                columns.extend(self.enum_column(
                    table.schema.as_deref(),
                    &table.name,
                    state,
                    ty,
                    change,
                )?);
            }
        }

        for stray in &self.strays {
            for state in &stray.columns {
                columns.extend(self.enum_column(
                    stray.table.schema,
                    stray.table.name,
                    state,
                    ty,
                    change,
                )?);
            }
        }

        Ok(Some(EnumChange {
            columns,
            rename: match *change {
                TypeChange::RenameValue { from, to } => Some((from, to)),
                _ => None,
            },
        }))
    }

    /// What `change` of the enum `ty` does to the column `state`, if that is
    /// one of it.
    fn enum_column(
        &self,
        schema: Option<&str>,
        table: &str,
        state: &ColumnState<M>,
        ty: TypeRef,
        change: &TypeChange,
    ) -> Result<Option<EnumColumn>, ValidationError> {
        let Some(used) = state.uses.as_ref().filter(|used| used.ty == ty) else {
            return Ok(None);
        };
        let column = &state.column.name;
        let after = changed(&used.labels, change).map_err(|label| EnumColumnError::Unknown {
            table: table.to_owned(),
            column: column.clone(),
            label: label.to_owned(),
        })?;

        if self.engine == Engine::MySql {
            let mut used = used.clone();

            used.labels.clone_from(&after);
            spell::declared(
                self.engine,
                &ColumnDef::new(used.column, used.written),
                Some(&used),
            )?;
        }

        Ok(Some(EnumColumn {
            schema: schema.map(str::to_owned),
            table: table.to_owned(),
            column: column.clone(),
            set: used.form == Form::Set,
            before: used.labels.clone(),
            after,
        }))
    }
}

/// `labels` after `change`, or the label it names that isn't one of them. A
/// label that is there already stays where it is: the column was created
/// with it.
fn changed(
    labels: &[&'static str],
    change: &TypeChange,
) -> Result<Vec<&'static str>, &'static str> {
    let mut labels = labels.to_vec();
    let position = |label| labels.iter().position(|own| *own == label).ok_or(label);

    match *change {
        TypeChange::AddValue {
            value,
            position: at,
        } if position(value).is_err() => {
            let index = match at {
                ValuePosition::Before(label) => position(label)?,
                ValuePosition::After(label) => position(label)? + 1,
                _ => labels.len(),
            };

            labels.insert(index, value);
        }
        TypeChange::RenameValue { from, to } => match (position(from), position(to)) {
            (Ok(old), Err(_)) => labels[old] = to,
            (Ok(old), Ok(_)) => drop(labels.remove(old)),
            (Err(_), Ok(_)) => {}
            (Err(missing), Err(_)) => return Err(missing),
        },
        _ => {}
    }

    Ok(labels)
}
