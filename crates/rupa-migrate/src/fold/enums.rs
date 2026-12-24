//! What enum steps do to the columns of the enum where the engine has no
//! types of one's own: MySQL's columns list the labels themselves, and
//! SQLite's keep them as text.

use rupa_core::schema::{ColumnDef, SchemaOp, TypeChange, TypeRef, ValuePosition};

use super::names::Name;
use super::parts::{ColumnState, Form, TypeBody, TypeUse};
use super::{Context, FoldErrorKind, spell};
use crate::{
    Engine, EnumChange, EnumColumn, EnumColumnError, EnumColumnKind, LabelRename, ValidationError,
};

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
    /// search path tells `status` from `public.status`, so a step on one
    /// means the other if that is the only one there is.
    pub(super) fn known_as(&self, ty: TypeRef) -> TypeRef {
        if self.engine == Engine::Postgres {
            return ty;
        }

        let known = self
            .holders()
            .flat_map(|(.., columns)| columns)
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

    /// The columns of every table: its schema, its name and its columns.
    fn holders(&self) -> impl Iterator<Item = (Option<&str>, &str, &[ColumnState<M>])> {
        let tables = self
            .tables
            .iter()
            .map(|own| (own.schema.as_deref(), own.name.as_str(), &*own.columns));
        let strays = self
            .strays
            .iter()
            .map(|own| (own.table.schema, own.table.name, &*own.columns));

        tables.chain(strays)
    }

    /// Whether `change` of the enum `ty` may miss a column of it, which no
    /// step rupa can read told of: none is known although no step certainly
    /// made the type since the last one it can't read, or one may be of the
    /// type under another name. If only some of the columns are known, that
    /// shows only where no step made the type.
    pub(super) fn may_miss(&self, ty: TypeRef, change: &TypeChange) -> bool {
        let used = || {
            self.holders()
                .flat_map(|(.., columns)| columns)
                .filter_map(|state| state.uses.as_ref())
                .filter(|used| self.changes(used, change))
        };
        let changes = match change {
            TypeChange::AddValue { .. } => self.engine == Engine::MySql,
            TypeChange::RenameValue { .. } => self.engine != Engine::Postgres,
            _ => false,
        };
        let reached = used().any(|used| used.ty == ty);
        let hidden = match self.find_type(ty.into()) {
            Some(at) => !reached && !self.types[at].made.certain(self.epoch),
            None => !reached || self.epoch > 0,
        };

        changes && (hidden || used().any(|used| used.name().may_be(self.engine, ty.into())))
    }

    /// Whether `change` changes a column of the use `used` in the database.
    /// On SQLite only a renamed label does, in the text of the rows; a set
    /// keeps the positions of its labels.
    fn changes(&self, used: &TypeUse, change: &TypeChange) -> bool {
        self.engine != Engine::Sqlite
            || (used.form != Form::Set && matches!(change, TypeChange::RenameValue { .. }))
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
            state.column.ty = spell::column_type(engine, used.written, Some(used));

            if engine == Engine::MySql {
                let def = ColumnDef::new(used.column, used.written);

                state.column.declared = spell::declared(engine, &def, Some(used))?;
            }
        }

        Ok(())
    }

    /// Forgets which columns are of the enum `ty`, which is dropped, and
    /// which hold sets of it: they stay as they are, and a type that takes
    /// the name later isn't theirs.
    pub(super) fn forget_users(&mut self, ty: TypeRef) {
        for state in self.columns_mut() {
            state.uses.take_if(|used| used.ty == ty);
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

        for (schema, table, states) in self.holders() {
            for state in states {
                columns.extend(self.enum_column(schema, table, state, ty, change)?);
            }
        }

        Ok(Some(EnumChange {
            columns,
            rename: match *change {
                TypeChange::RenameValue { from, to } if from != to => {
                    Some(LabelRename { from, to })
                }
                _ => None,
            },
        }))
    }

    /// What `change` of the enum `ty` does to the column `state`, if that is
    /// one of it. SQLite declares no labels, so there a column can take any
    /// change.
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
        let labels = match changed(&used.labels, change) {
            Ok(labels) => labels,
            Err(_) if self.engine == Engine::Sqlite => used.labels.clone(),
            Err(label) => {
                return Err(EnumColumnError::Unknown {
                    table: table.to_owned(),
                    column: column.clone(),
                    label: label.to_owned(),
                }
                .into());
            }
        };
        let after = TypeUse { labels, ..*used };

        if self.engine == Engine::MySql {
            let def = ColumnDef::new(used.column, used.written);

            spell::declared(self.engine, &def, Some(&after))?;
        }

        Ok(Some(EnumColumn {
            schema: schema.map(str::to_owned),
            table: table.to_owned(),
            column: column.clone(),
            kind: match used.form {
                Form::Set => EnumColumnKind::Set,
                Form::One | Form::Array => EnumColumnKind::Enum,
            },
            before: used.labels.clone(),
            after: after.labels,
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
        TypeChange::RenameValue { from, to } if from != to => {
            match (position(from), position(to)) {
                (Ok(old), Err(_)) => labels[old] = to,
                (Ok(old), Ok(_)) => drop(labels.remove(old)),
                (Err(_), Ok(_)) => {}
                (Err(missing), Err(_)) => return Err(missing),
            }
        }
        _ => {}
    }

    Ok(labels)
}
