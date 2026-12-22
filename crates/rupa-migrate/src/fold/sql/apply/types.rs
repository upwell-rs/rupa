//! Types that SQL creates, alters and drops.

use super::columns::apply_edit;
use crate::fold::labels::{LabelChange, Place};
use crate::fold::names::{Name, Qualified};
use crate::fold::parts::{ColumnState, TypeBody, Value};
use crate::fold::sql::change::{
    ColumnEdit, Drop, FieldEdit, NewBody, NewColumn, NewPlace, NewType, TypeEdit,
};
use crate::fold::sql::reader::Former;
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
            NewBody::Enum(labels) => {
                TypeBody::Enum(labels.iter().map(|label| self.label(by, label)).collect())
            }
            NewBody::Composite(fields) => TypeBody::Composite(
                fields
                    .iter()
                    .map(|field| self.sql_column(by, field))
                    .collect::<Result<_, _>>()?,
            ),
            NewBody::Domain(base) => TypeBody::Domain(Box::new(self.domain_base(by, base)?)),
            NewBody::Other => TypeBody::Other,
        };

        self.make_type(by, self.canonical(new.name.ty()), body, new.docs.clone())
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
            TypeEdit::Rename(to) => {
                self.reader.former.push(Former::of(name.name, to));

                self.rename_type(by, name, self.renamed(name, to))
            }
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
        }
    }

    /// Adds a label unless the enum has it. When checking, one that wasn't
    /// known may have been there.
    fn add_missing_label(
        &mut self,
        by: &M,
        name: Name<'_>,
        label: &str,
        add: LabelChange<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        if self
            .find_type(name)
            .is_some_and(|at| self.member(at, label).is_some())
        {
            return Ok(());
        }

        self.change_labels(by, name, add)?;

        if self.mode == Mode::Check
            && let Some(at) = self.find_type(name)
            && let TypeBody::Enum(labels) = &mut self.types[at].body
        {
            for own in labels.iter_mut().filter(|own| own.name == label) {
                own.made.doubt();
            }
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

        Ok(())
    }

    pub(super) fn sql_drop_types(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        let mut names = Vec::with_capacity(dropped.names.len());

        for name in &dropped.names {
            let name = self.canonical(name.ty());

            if dropped.if_exists && self.find_type(name).is_none() {
                self.touch(name);
            } else {
                names.push(Qualified::from(name));
            }
        }

        let known: Vec<_> = self.types.iter().map(|ty| ty.ty.clone()).collect();

        self.drop_types(by, &names, dropped.drops)?;

        if dropped.drops == Drops::Alone {
            return Ok(());
        }

        let gone: Vec<_> = known
            .into_iter()
            .filter(|ty| self.find_type(ty.ty()).is_none())
            .map(|ty| ty.name)
            .collect();

        self.reached(&gone)
    }
}
