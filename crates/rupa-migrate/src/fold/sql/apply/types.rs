//! Types that SQL creates, alters and drops.

use super::columns::apply_edit;
use crate::fold::labels::{LabelChange, Place};
use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::{ColumnState, TypeBody, Value};
use crate::fold::sql::change::{
    ColumnEdit, DomainConstraint, Drop, FieldEdit, NOT_NULL, NewBody, NewColumn, NewPlace, NewType,
    TypeEdit,
};
use crate::fold::sql::objects::Target;
use crate::fold::state::Scope;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode};

impl NewPlace {
    fn borrowed(&self) -> Place<'_> {
        match self {
            Self::Last => Place::Last,
            Self::Before(label) => Place::Before(label),
            Self::After(label) => Place::After(label),
        }
    }
}

impl<M: Clone> Context<M> {
    pub(super) fn sql_type(&mut self, by: &M, new: &NewType) -> Result<(), FoldErrorKind<M>> {
        let body = match &new.body {
            NewBody::Enum(labels) => TypeBody::Enum(
                (0..)
                    .zip(labels)
                    .map(|(bit, label)| self.label(by, label, bit))
                    .collect(),
            ),
            NewBody::Composite(fields) => TypeBody::Composite(
                fields
                    .iter()
                    .map(|field| self.sql_column(by, field))
                    .collect::<Result<_, _>>()?,
            ),
            NewBody::Domain { base, .. } => TypeBody::Domain(Box::new(self.domain_base(by, base)?)),
            NewBody::Other => TypeBody::Other,
        };

        let name = self.canonical(new.name.ty());

        self.make_type(by, name, body, new.docs.clone())?;

        if let NewBody::Domain { not_null, .. } = &new.body
            && let Some(at) = self.find_type(name)
        {
            self.types[at].not_null.clone_from(not_null);
        }

        Ok(())
    }

    /// The base of a domain. One without a default takes that of the domain
    /// under it, as it is now.
    fn domain_base(&self, by: &M, new: &NewColumn) -> Result<ColumnState<M>, FoldErrorKind<M>> {
        let mut state = self.sql_column(by, new)?;
        let under = state
            .own_type()
            .filter(|_| state.value == Value::Unsaid)
            .and_then(|used| self.find_type(used.name()));

        if let Some(at) = under
            && let TypeBody::Domain(base) = &self.types[at].body
        {
            state.column.supplied = base.column.supplied;
            state.value = base.value.clone();
        }

        Ok(state)
    }

    pub(super) fn sql_alter_type(
        &mut self,
        by: &M,
        name: &Qualified,
        change: &TypeEdit,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(name.ty());

        match change {
            TypeEdit::Rename(to) => self.rename_type(by, name, self.renamed(name, to)),
            TypeEdit::AddValue {
                label,
                place,
                if_not_exists,
            } => {
                let add = LabelChange::Add {
                    label,
                    place: place.borrowed(),
                };

                if *if_not_exists {
                    self.add_missing_label(by, name, label, add)
                } else {
                    self.change_labels(by, name, add)
                }
            }
            TypeEdit::RenameValue { from, to } => {
                self.change_labels(by, name, LabelChange::Rename { from, to })
            }
            TypeEdit::RenameField { from, to } => match self.ty(name)? {
                Some(at) => self.rename_member(by, at, from, to),
                None => Ok(()),
            },
            TypeEdit::Fields(edits) => match self.ty(name)? {
                Some(at) => edits
                    .iter()
                    .try_for_each(|edit| self.edit_field(by, at, edit)),
                None => Ok(()),
            },
            TypeEdit::Domain(edit) => match self.ty(name)? {
                Some(at) => self.edit_domain(at, edit),
                None => Ok(()),
            },
            TypeEdit::DomainConstraint(edit) => match self.ty(name)? {
                Some(at) => self.constrain_domain(at, edit),
                None => Ok(()),
            },
        }
    }

    /// Adds a label unless the enum has it, refusing a type that is gone. When
    /// checking, a label that wasn't known may have been there. The database
    /// then skips the statement wherever the label was to go, so what else is
    /// wrong is ignored.
    fn add_missing_label(
        &mut self,
        by: &M,
        name: Name<'_>,
        label: &str,
        add: LabelChange<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        if self
            .ty(name)?
            .is_some_and(|at| self.member(at, label).is_some())
        {
            return Ok(());
        }

        let added = self.change_labels(by, name, add);

        if self.mode == Mode::Fold {
            return added;
        }

        let Some(at) = self.find_type(name) else {
            return Ok(());
        };

        match self.member(at, label) {
            Some(own) => {
                if let TypeBody::Enum(labels) = &mut self.types[at].body {
                    labels[own].made.doubt();
                }
            }
            None => self.bury(Scope::Type(at), Name::member(Space::Label, label), None),
        }

        Ok(())
    }

    fn edit_field(&mut self, by: &M, at: usize, edit: &FieldEdit) -> Result<(), FoldErrorKind<M>> {
        match edit {
            FieldEdit::Add(field) => self.add_field(at, self.sql_column(by, field)?),
            FieldEdit::Drop { name, if_exists } => {
                if *if_exists && self.member(at, name).is_none() {
                    return Ok(());
                }

                self.drop_field(by, at, name)
            }
            FieldEdit::Type(field) => self.retype_field(at, self.sql_column(by, field)?),
        }
    }

    fn edit_domain(&mut self, at: usize, edit: &ColumnEdit) -> Result<(), FoldErrorKind<M>> {
        if !matches!(self.types[at].body, TypeBody::Domain(_)) {
            return Ok(());
        }

        let retyped = self.retyped(edit)?;

        if let TypeBody::Domain(base) = &mut self.types[at].body {
            apply_edit(base, edit, retyped);
        }

        if *edit == ColumnEdit::Nullable(true) {
            self.types[at].not_null = None;
        }

        Ok(())
    }

    /// Changes a constraint of the domain at `at`. The name PostgreSQL gives
    /// a `NOT NULL` without one depends on the other constraints, so it isn't
    /// known.
    fn constrain_domain(
        &mut self,
        at: usize,
        edit: &DomainConstraint,
    ) -> Result<(), FoldErrorKind<M>> {
        let state = &mut self.types[at];
        let TypeBody::Domain(base) = &mut state.body else {
            return Ok(());
        };
        let nullable = &mut base.column.nullable;
        let unnamed = !*nullable && state.not_null.is_none();

        match edit {
            DomainConstraint::NotNull(name) => {
                if *nullable {
                    *nullable = false;
                    state.not_null.clone_from(name);
                }
            }
            DomainConstraint::Rename { from, .. } | DomainConstraint::Drop(from)
                if unnamed && from.contains(NOT_NULL) =>
            {
                return self.unreadable();
            }
            DomainConstraint::Rename { from, to } => {
                if state.not_null.as_ref() == Some(from) {
                    state.not_null = Some(to.clone());
                }
            }
            DomainConstraint::Drop(name) => {
                if state.not_null.as_ref() == Some(name) {
                    *nullable = true;
                    state.not_null = None;
                }
            }
        }

        Ok(())
    }

    pub(super) fn sql_drop_types(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        let mut names = Vec::with_capacity(dropped.names.len());
        let mut missing = Vec::new();

        for name in &dropped.names {
            let name = self.canonical(name.ty());

            if dropped.if_exists && self.find_type(name).is_none() {
                self.touch(name);

                if dropped.drops == Drops::Cascade {
                    missing.push(Target::Relation(name.into()));
                }
            } else {
                names.push(Qualified::from(name));
            }
        }

        if dropped.drops == Drops::Alone {
            return self.drop_types(by, &names, Drops::Alone);
        }

        let known: Vec<_> = self.types.iter().map(|ty| ty.ty.clone()).collect();

        self.drop_types(by, &names, Drops::Cascade)?;

        let gone: Vec<_> = known
            .into_iter()
            .filter(|ty| self.find_type(ty.ty()).is_none())
            .map(Target::Type)
            .chain(missing)
            .collect();

        self.take_along(by, gone)
    }
}
