//! Columns as SQL writes them, with the types they are of.

use crate::database::types::column_type;
use crate::fold::label_bit::Kept;
use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::{ColumnState, Form, Origin, TypeBody, TypeUse, Value};
use crate::fold::sql::change::{BaseType, ColumnEdit, DataType, NewColumn};
use crate::fold::sql::mysql;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, expression};
use crate::{DatabaseColumn, DatabaseColumnType, Engine, Supplied};

/// A type as the database reports it, and the one with a name it is.
pub(super) struct Resolved {
    declared: String,
    ty: DatabaseColumnType,
    uses: Option<TypeUse>,
}

impl<M: Clone> Context<M> {
    /// The column `new`, after checking the type it is of.
    pub(super) fn sql_column(
        &self,
        by: &M,
        new: &NewColumn,
    ) -> Result<ColumnState<M>, FoldErrorKind<M>> {
        let Resolved { declared, ty, uses } = self.resolved(&new.ty)?;

        Ok(ColumnState {
            made: self.made(by),
            origin: Origin::Sql,
            column: DatabaseColumn {
                nullable: new.nullable,
                supplied: new.supplied,
                comment: new.comment.clone(),
                docs: new.docs.clone(),
                ..DatabaseColumn::new(new.name.as_str(), declared, ty)
            },
            uses,
            bits: None,
            former: Vec::new(),
            value: new.value.clone(),
            sequences: Vec::new(),
        })
    }

    /// The type `edit` gives a column, if it gives one, which is all of an
    /// edit that can be refused.
    pub(super) fn retyped(&self, edit: &ColumnEdit) -> Result<Option<Resolved>, FoldErrorKind<M>> {
        match edit {
            ColumnEdit::Type(ty) => self.resolved(ty).map(Some),
            _ => Ok(None),
        }
    }

    /// `ty` as the database reports it. One no step made may be of an
    /// extension, so it is only unknown.
    fn resolved(&self, ty: &DataType) -> Result<Resolved, FoldErrorKind<M>> {
        let suffix = if ty.array { "[]" } else { "" };
        let (name, arguments) = match &ty.base {
            BaseType::BuiltIn(spelled) => {
                let declared = format!("{spelled}{suffix}");

                return Ok(Resolved {
                    ty: column_type(self.engine, &declared),
                    declared,
                    uses: None,
                });
            }
            BaseType::Named { name, arguments } => (self.canonical(name.ty()), arguments),
        };
        let found = self.find_type(name);
        let known = found.is_some_and(|at| !matches!(self.types[at].body, TypeBody::Other));

        if found.is_none() {
            self.not_gone(name)?;
        }

        let mut uses = TypeUse {
            ty: name.into(),
            form: Form::One,
            written: None,
            labels: self
                .labels_of(name)
                .map(|labels| labels.map(str::to_owned).collect())
                .unwrap_or_default(),
            kept: Kept::default(),
        };
        let declared = format!("{}{arguments}{suffix}", uses.spelling());
        let mut ty_of = if known {
            let Qualified { schema, name } = uses.ty.clone();

            DatabaseColumnType::Named { schema, name }
        } else {
            DatabaseColumnType::Unknown
        };

        if ty.array {
            uses.form = Form::Array;

            if known {
                ty_of = DatabaseColumnType::Array(Box::new(ty_of));
            }
        }

        Ok(Resolved {
            declared,
            ty: ty_of,
            uses: Some(uses),
        })
    }

    /// Refuses the type `name` if a certain step dropped or renamed it, unless
    /// it is that of the rows of a relation now.
    pub(super) fn not_gone(&self, name: Name<'_>) -> Result<(), FoldErrorKind<M>> {
        let relation = Name {
            space: Space::Table,
            ..name
        };

        if self.find_table(relation).is_some() || self.is_beside(relation) {
            return Ok(());
        }

        match self.graves.find(self.engine, name).flatten() {
            Some(end) if end.since == self.epoch && !self.aliased(name) => {
                Err(end.refuse(self.object(Scope::Database, name)))
            }
            _ => Ok(()),
        }
    }

    /// The columns of the table `at` that are computed from `column`, which
    /// go with it.
    pub(super) fn computed_from(&self, at: usize, column: &str) -> Vec<String> {
        self.tables[at]
            .columns
            .iter()
            .filter(|own| own.column.supplied == Some(Supplied::Computed))
            .filter(|own| match &own.value {
                Value::Expression(text) => self.names_column(text, column),
                _ => false,
            })
            .map(|own| own.column.name.clone())
            .collect()
    }

    /// Every name in the expression `text` that may be a column's.
    fn columns_of(&self, text: &str) -> Vec<String> {
        match self.engine {
            Engine::MySql => mysql::columns(text),
            engine => expression::columns_on(engine, text),
        }
    }

    /// Whether the expression `text` names `column`.
    fn names_column(&self, text: &str, column: &str) -> bool {
        self.columns_of(text)
            .iter()
            .any(|own| self.same(Space::Column, own, column))
    }

    /// The columns of the table `at` that the expression `text` names, each
    /// once, in its order.
    pub(super) fn columns_named(&self, at: usize, text: &str) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();

        for column in self.columns_of(text) {
            if let Some(found) = self.find_column(at, &column) {
                let name = &self.tables[at].columns[found].column.name;

                if !named.contains(name) {
                    named.push(name.clone());
                }
            }
        }

        named
    }

    /// The name of the column `name` within its table.
    pub(super) const fn column_name(name: &str) -> Name<'_> {
        Name::member(Space::Column, name)
    }
}

/// Changes the column `state` as `edit` says, with the type
/// [`retyped`](Context::retyped) found for it.
pub(super) fn apply_edit<M>(
    state: &mut ColumnState<M>,
    edit: &ColumnEdit,
    retyped: Option<Resolved>,
) {
    if let Some(Resolved { declared, ty, uses }) = retyped {
        state.column.declared = declared;
        state.column.ty = ty;
        state.uses = uses;
        state.bits = None;
    }

    match edit {
        ColumnEdit::Type(_) => {}
        ColumnEdit::Nullable(nullable) => state.column.nullable = *nullable,
        ColumnEdit::Supplied(supplied, value) => {
            state.column.supplied = *supplied;
            state.column.nullable &= *supplied != Some(Supplied::Identity);
            state.value = value.clone();
        }
        ColumnEdit::Unsupplied(kind) => {
            let null = *kind == Supplied::Default && state.value == Value::Null;

            if null || state.column.supplied == Some(*kind) {
                state.column.supplied = None;
                state.value = Value::Unsaid;
            }
        }
    }
}
