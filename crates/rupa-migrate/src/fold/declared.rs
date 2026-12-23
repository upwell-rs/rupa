//! The enums plans declare and the columns they give them, for schema
//! generation. No database but PostgreSQL keeps them, so the folded
//! [`DatabaseSchema`](crate::DatabaseSchema) can't say.
//!
//! Hidden: `rupa-build` is its one user.

use super::parts::{Form, TypeBody, TypeState};
use super::{Context, Folder, Mode};
use crate::{Catalog, Engine, MigrationInfo, SchemaEffect};

/// An enum a plan declares.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredEnum {
    /// Its schema, if the plan names one.
    pub schema: Option<String>,
    /// Its name.
    pub name: String,
    /// Its labels, in the enum's order.
    pub labels: Vec<DeclaredLabel>,
    /// The columns the plans give it.
    pub columns: Vec<DeclaredColumn>,
}

/// A label of a [`DeclaredEnum`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredLabel {
    /// The label.
    pub name: String,
    /// The bit a set of the enum keeps for it on PostgreSQL and SQLite: the
    /// labels count up in the order they were added.
    pub bit: u32,
}

/// A column of a [`DeclaredEnum`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredColumn {
    /// The schema of its table, if the plan names one.
    pub schema: Option<String>,
    /// Its table.
    pub table: String,
    /// Its name.
    pub column: String,
    /// It holds a set of the enum's labels, not one of them.
    pub set: bool,
}

impl Folder {
    /// The enums declared so far, with the columns of them.
    #[doc(hidden)]
    pub fn declared_enums(&self) -> Vec<DeclaredEnum> {
        self.context.declared_enums()
    }

    /// The enums the up bodies of `catalog` leave declared on `engine`, and
    /// their columns. Nothing is refused: what can't be read is passed over.
    #[doc(hidden)]
    pub fn followed_enums<M: MigrationInfo>(
        engine: Engine,
        catalog: &Catalog<'_, M>,
    ) -> Vec<DeclaredEnum> {
        let mut context: Context<()> = Context::new(engine, Mode::Check);
        let snapshot = catalog
            .snapshots()
            .filter(|entry| entry.plan.is_some() && entry.schema_effect == SchemaEffect::Analyzed)
            .max_by_key(|entry| entry.version);
        let after = snapshot.map(|entry| entry.version);

        if let Some(snapshot) = snapshot {
            context.follow_body(&(), snapshot.plan.as_ref());
            context.follow_covered(snapshot, catalog.incrementals(), |_| ());
        }

        for entry in catalog.incrementals().filter(|entry| {
            after.is_none_or(|after| entry.version > after)
                && entry.schema_effect == SchemaEffect::Analyzed
        }) {
            context.follow_body(&(), entry.plan.as_ref());
        }

        context.declared_enums()
    }
}

impl<M: Clone> Context<M> {
    fn declared_enums(&self) -> Vec<DeclaredEnum> {
        self.types
            .iter()
            .filter_map(|ty| self.declared_enum(ty))
            .collect()
    }

    /// The enum `ty`, if it is one.
    fn declared_enum(&self, ty: &TypeState<M>) -> Option<DeclaredEnum> {
        let TypeBody::Enum(labels) = &ty.body else {
            return None;
        };
        let columns = self
            .holders()
            .flat_map(|(schema, table, columns)| {
                columns.iter().filter_map(move |state| {
                    let used = state.uses.as_ref()?;
                    let set = match used.form {
                        Form::One => false,
                        Form::Set => true,
                        Form::Array => return None,
                    };

                    used.name()
                        .is(self.engine, ty.name())
                        .then(|| DeclaredColumn {
                            schema: schema.map(str::to_owned),
                            table: table.to_owned(),
                            column: state.column.name.clone(),
                            set,
                        })
                })
            })
            .collect();

        Some(DeclaredEnum {
            schema: ty.ty.schema.clone(),
            name: ty.ty.name.clone(),
            labels: labels
                .iter()
                .map(|label| DeclaredLabel {
                    name: label.name.clone(),
                    bit: label.bit,
                })
                .collect(),
            columns,
        })
    }
}
