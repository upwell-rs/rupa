//! What enum steps do to the columns of the enum where the engine has no
//! types of one's own: MySQL's columns list the labels themselves, and
//! SQLite's keep them as text.

use rupa_core::schema::{ColumnDef, SchemaOp, TypeChange, TypeRef};
use rupa_sql::ddl::CurrentType;

use super::label_bit::Kept;
use super::labels::LabelChange;
use super::names::{Name, Qualified};
use super::parts::{self, ColumnState, Form, TypeBody, TypeState, TypeUse, Written};
use super::{Context, FoldErrorKind, spell};
use crate::{
    Engine, EnumChange, EnumColumn, EnumColumnError, EnumColumnKind, LabelRename, ValidationError,
};

impl<M: Clone> Context<M> {
    /// The enum with its labels, or the composite, that `ty` is by now, if a
    /// step made it.
    pub(crate) fn current(&self, ty: TypeRef) -> Option<CurrentType<'_>> {
        let at = self.find_type(self.known_as(self.canonical(ty.into())))?;

        match &self.types[at].body {
            TypeBody::Enum(labels) => Some(CurrentType::Enum(
                labels.iter().map(|label| label.name.as_str()).collect(),
            )),
            TypeBody::Composite(_) => Some(CurrentType::Composite),
            _ => None,
        }
    }

    /// The labels the enum `ty` has by now, if a step made it.
    pub(super) fn labels_of(&self, ty: Name<'_>) -> Option<impl Iterator<Item = &str>> {
        let at = self.find_type(self.known_as(ty))?;

        match &self.types[at].body {
            TypeBody::Enum(labels) => Some(labels.iter().map(|label| label.name.as_str())),
            _ => None,
        }
    }

    /// The name the steps so far know `ty` by. Without types of one's own no
    /// search path tells `status` from `public.status`, so a step on one
    /// means the other if that is the only one there is.
    pub(super) fn known_as<'n>(&'n self, ty: Name<'n>) -> Name<'n> {
        if self.engine == Engine::Postgres {
            return ty;
        }

        let known = self
            .holders()
            .flat_map(|(.., columns)| columns)
            .filter_map(|column| Some(column.uses.as_ref()?.name()))
            .chain(self.types.iter().map(TypeState::name));
        let mut near: Option<Name<'n>> = None;

        for own in known {
            if own.is(self.engine, ty) {
                return ty;
            }

            if own.may_be(self.engine, ty) {
                if near.is_some_and(|near| !near.is(self.engine, own)) {
                    return ty;
                }

                near = Some(own);
            }
        }

        near.unwrap_or(ty)
    }

    /// The columns of every table: its schema, its name and its columns.
    pub(super) fn holders(&self) -> impl Iterator<Item = (Option<&str>, &str, &[ColumnState<M>])> {
        let tables = self
            .tables
            .iter()
            .map(|own| (own.schema.as_deref(), own.name.as_str(), &*own.columns));
        let strays = self.strays.iter().map(|own| {
            (
                own.table.schema.as_deref(),
                own.table.name.as_str(),
                &*own.columns,
            )
        });

        tables.chain(strays)
    }

    /// Whether `change` of the enum `ty` may miss a column of it, which no
    /// step rupa can read told of: none is known although no step certainly
    /// made the type since the last one it can't read, or one may be of the
    /// type under another name, or a snapshot in SQL doesn't show one that the
    /// migrations it covers made. If only some of the columns are known, that
    /// shows only where no step made the type.
    ///
    /// A column SQL made lists the labels without telling whose they are, so
    /// one with those of the enum may be one of it too. On SQLite it only
    /// says that it is text, so it may be if its check lists them, or if no
    /// column of the enum is known.
    pub(super) fn may_miss(&self, ty: Name<'_>, change: LabelChange<'_>) -> bool {
        let used = || {
            self.holders()
                .flat_map(|(.., columns)| columns)
                .filter_map(|state| state.uses.as_ref())
                .filter(|used| self.changes(used, change))
        };
        let changes = match change {
            LabelChange::Add { .. } => self.engine == Engine::MySql,
            LabelChange::Rename { .. } => self.engine != Engine::Postgres,
        };
        let reached = used().any(|used| used.name().is(self.engine, ty));
        let look_alike = || {
            if self.engine == Engine::Sqlite {
                return self.may_be_text(ty, reached);
            }

            self.labels_of(ty).is_some_and(|labels| {
                let labels: Vec<&str> = labels.collect();

                self.holders()
                    .flat_map(|(.., columns)| columns)
                    .any(|state| state.lists(&labels))
            })
        };
        let missed = || {
            self.missed
                .iter()
                .filter(|used| self.changes(used, change))
                .map(TypeUse::name)
                .any(|own| own.is(self.engine, ty) || own.may_be(self.engine, ty))
        };
        let hidden = match self.find_type(ty) {
            Some(at) => !reached && !self.types[at].made.certain(self.epoch),
            None => !reached || self.epoch > 0,
        };

        changes
            && (hidden
                || missed()
                || used().any(|used| used.name().may_be(self.engine, ty))
                || look_alike())
    }

    /// Whether a column SQL made may hold the enum `ty` as text on SQLite,
    /// given whether another column of it is known.
    fn may_be_text(&self, ty: Name<'_>, known: bool) -> bool {
        let labels: Vec<&str> = self.labels_of(ty).into_iter().flatten().collect();

        self.tables.iter().any(|table| {
            table
                .columns
                .iter()
                .filter(|state| state.is_plain_text())
                .any(|state| !known || table.checks(&state.column.name, &labels))
        })
    }

    /// Whether `change` changes a column of the use `used` in the database.
    /// On SQLite only a renamed label does, in the text of the rows; a set
    /// keeps the positions of its labels.
    fn changes(&self, used: &TypeUse, change: LabelChange<'_>) -> bool {
        self.engine != Engine::Sqlite
            || (used.form != Form::Set && matches!(change, LabelChange::Rename { .. }))
    }

    /// Makes `change` to the labels of each column of the enum `ty`. A
    /// column that can't take it keeps its labels: they aren't what the
    /// steps say, which is refused once the step runs.
    pub(super) fn relabel(
        &mut self,
        ty: &Qualified,
        change: LabelChange<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;

        for state in self.columns_mut() {
            let Some(used) = state
                .uses
                .as_mut()
                .filter(|used| used.is_of(engine, ty.ty()))
            else {
                continue;
            };
            let Ok(labels) = change.applied(&used.labels) else {
                continue;
            };

            used.labels = labels;
            parts::relabel(&mut state.column.ty, &used.labels);

            if let Some(Written { column, ty }) = used.written.filter(|_| engine == Engine::MySql) {
                let def = ColumnDef::new(column, ty);

                state.column.declared = spell::declared(engine, &def, Some(used))?;
            }
        }

        Ok(())
    }

    /// Forgets which columns are of the enum `ty`, which is dropped, and
    /// which hold sets of it: they stay as they are, and a type that takes
    /// the name later isn't theirs.
    pub(super) fn forget_users(&mut self, ty: &Qualified) {
        self.drop_bits(ty.ty());
        self.missed.retain(|used| used.ty != *ty);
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
            change: step @ (TypeChange::AddValue { .. } | TypeChange::RenameValue { .. }),
        } = op
        else {
            return Ok(None);
        };

        let Some(change) = LabelChange::planned(step).filter(|_| self.engine != Engine::Postgres)
        else {
            return Ok(None);
        };
        let ty = self.known_as((*ty).into());
        let mut columns = Vec::new();

        for (schema, table, states) in self.holders() {
            for state in states {
                columns.extend(self.enum_column(schema, table, state, ty, change)?);
            }
        }

        Ok(Some(EnumChange {
            columns,
            rename: match *step {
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
        ty: Name<'_>,
        change: LabelChange<'_>,
    ) -> Result<Option<EnumColumn>, ValidationError> {
        let Some(used) = state
            .uses
            .as_ref()
            .filter(|used| used.name().is(self.engine, ty))
        else {
            return Ok(None);
        };
        let column = &state.column.name;
        let labels = match change.applied(&used.labels) {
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
        let after = TypeUse {
            ty: used.ty.clone(),
            form: used.form,
            written: used.written,
            labels,
            kept: Kept::default(),
        };

        if let Some(Written { column, ty }) = used.written.filter(|_| self.engine == Engine::MySql)
        {
            let def = ColumnDef::new(column, ty);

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
