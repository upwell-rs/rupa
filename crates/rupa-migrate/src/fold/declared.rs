//! The enums plans declare and the columns they give them, for schema
//! generation. No database but PostgreSQL keeps them, so the folded
//! [`DatabaseSchema`](crate::DatabaseSchema) can't say.
//!
//! Hidden: `rupa-build` is its one user.

use std::sync::Arc;

use super::bits::BitDoubt;
use super::names::Name;
use super::parts::{Form, TypeBody};
use super::{Context, Folder, Mode};
use crate::{Catalog, Engine, MigrationInfo, Plan, SchemaEffect};

/// An enum a plan declares. PostgreSQL's `public` and SQLite's `main` are left
/// out of its names, as `read_schema` leaves them out.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredEnum {
    /// Its schema, if the plan names one.
    pub schema: Option<String>,
    /// Its name.
    pub name: String,
    /// Its labels, in the enum's order.
    pub labels: Vec<DeclaredLabel>,
    /// Why the bits of the labels aren't certain, if they aren't.
    pub doubt: Option<BitDoubt>,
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
    /// one an enum of the application says it has, or else the next one when
    /// it was added.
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
    /// What it holds.
    pub form: DeclaredForm,
}

/// A set column of an enum that has no name, and so no [`DeclaredEnum`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnnamedSet {
    /// The schema of its table, if the plan names one.
    pub schema: Option<String>,
    /// Its table.
    pub table: String,
    /// Its name.
    pub column: String,
    /// The bit of each label, in the enum's order.
    pub bits: Vec<u32>,
}

/// What a column of an enum holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeclaredForm {
    /// One of the labels.
    One,
    /// A set of the labels.
    Set,
}

/// What can be read of a migration a snapshot covers.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum CoveredBody<'a> {
    /// The steps of a plan.
    Plan(&'a Plan),
    /// A script.
    Script(&'a str),
    /// Nothing, so it may have changed anything.
    Unread,
}

impl Folder {
    /// The enums declared so far, with the columns of them.
    #[doc(hidden)]
    pub fn declared_enums(&self) -> Vec<DeclaredEnum> {
        self.context.declared_enums()
    }

    /// The set columns so far of enums without a name, which say their bits.
    #[doc(hidden)]
    pub fn unnamed_sets(&self) -> Vec<UnnamedSet> {
        let engine = self.context.engine;

        self.context
            .holders()
            .flat_map(|(schema, table, columns)| {
                let table = Name::table(schema, table).at_home(engine);

                columns.iter().filter_map(move |state| {
                    Some(UnnamedSet {
                        schema: table.schema.map(str::to_owned),
                        table: table.name.to_owned(),
                        column: state.column.name.clone(),
                        bits: state.bits.clone()?,
                    })
                })
            })
            .collect()
    }

    /// Takes from the migrations `covered`, in order, what the snapshot just
    /// folded, which stands for them, doesn't tell of enums: the order their
    /// labels were added in, and of which enum a column SQL made is.
    /// `snapshot` is its plan, unless it is a script. Nothing is refused.
    #[doc(hidden)]
    pub fn cover<'a>(
        &mut self,
        snapshot: Option<&Plan>,
        covered: impl IntoIterator<Item = (&'a str, CoveredBody<'a>)>,
    ) {
        let mut before: Context<Arc<str>> = Context::new(self.context.engine, Mode::Check);
        let mut followed = false;

        for (source, body) in covered {
            let by = Arc::from(source);

            followed = true;

            match body {
                CoveredBody::Plan(plan) => before.follow_body(&by, Some(plan)),
                CoveredBody::Script(sql) => {
                    before.follow_script(&by, sql);
                    before.end_migration();
                }
                CoveredBody::Unread => before.follow_body(&by, None),
            }
        }

        if followed {
            self.context.adopt(&before, snapshot);
        }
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
        let mut incrementals = catalog
            .incrementals()
            .filter(|entry| entry.schema_effect == SchemaEffect::Analyzed)
            .peekable();

        if let Some(snapshot) = snapshot
            && let Some(plan) = &snapshot.plan
        {
            while let Some(entry) = incrementals.next_if(|entry| entry.version <= snapshot.version)
            {
                context.follow_body(&(), entry.plan.as_ref());
            }

            context = context.replaced_by(plan);
        }

        for entry in incrementals {
            context.follow_body(&(), entry.plan.as_ref());
        }

        context.declared_enums()
    }
}

impl Context<()> {
    /// The schema `snapshot` makes, which stands for the migrations that left
    /// this one. If not all its steps can be read, what they left counts too.
    fn replaced_by(self, snapshot: &Plan) -> Self {
        let mut context = self.beside(Mode::Check);

        if !self.tells_all(&(), snapshot) {
            context.clone_from(&self);
            context.uncertain();
            context.unknown.clear();
        }

        context.follow_body(&(), Some(snapshot));
        context.adopt(&self, Some(snapshot));

        context
    }
}

impl<M: Clone> Context<M> {
    /// The enums steps made, then those only columns name, of which the
    /// steps made no type: only PostgreSQL has one, and a script may make it.
    fn declared_enums(&self) -> Vec<DeclaredEnum> {
        let engine = self.engine;
        let mut unmade: Vec<(Name<'_>, &[String])> = Vec::new();
        let made = self.types.iter().filter_map(|ty| match &ty.body {
            TypeBody::Enum(labels) => {
                let labels = labels.iter().map(|label| label.name.as_str());

                Some(self.declared_enum(ty.name(), labels))
            }
            _ => None,
        });
        let used = self
            .holders()
            .flat_map(|(.., columns)| columns)
            .filter_map(|state| state.uses.as_ref())
            .filter(|used| used.form != Form::Array && !used.labels.is_empty())
            .map(|used| (used.name().at_home(engine), &used.labels))
            .filter(|&(name, _)| {
                !self
                    .types
                    .iter()
                    .any(|ty| ty.name().at_home(engine).is(engine, name))
            });

        for (name, used) in used {
            let known = unmade.iter_mut().find(|(own, _)| own.is(engine, name));

            match known {
                Some((_, labels)) if labels.len() < used.len() => *labels = used,
                Some(_) => {}
                None => unmade.push((name, used)),
            }
        }

        made.chain(
            unmade
                .into_iter()
                .map(|(name, labels)| self.declared_enum(name, labels.iter().map(String::as_str))),
        )
        .collect()
    }

    /// The enum `ty` of `labels`, with its columns.
    fn declared_enum<'l>(
        &self,
        ty: Name<'_>,
        labels: impl Iterator<Item = &'l str> + Clone,
    ) -> DeclaredEnum {
        let engine = self.engine;
        let home = ty.at_home(engine);
        let (bits, doubt) = self.label_bits(ty, labels.clone());
        let columns = self
            .holders()
            .flat_map(|(schema, table, columns)| {
                let table = Name::table(schema, table).at_home(engine);

                columns.iter().filter_map(move |state| {
                    let used = state.uses.as_ref()?;
                    let form = match used.form {
                        Form::One => DeclaredForm::One,
                        Form::Set => DeclaredForm::Set,
                        Form::Array => return None,
                    };

                    used.name()
                        .at_home(engine)
                        .is(engine, home)
                        .then(|| DeclaredColumn {
                            schema: table.schema.map(str::to_owned),
                            table: table.name.to_owned(),
                            column: state.column.name.clone(),
                            form,
                        })
                })
            })
            .collect();

        DeclaredEnum {
            schema: home.schema.map(str::to_owned),
            name: home.name.to_owned(),
            labels: labels
                .zip(bits)
                .map(|(name, bit)| DeclaredLabel {
                    name: name.to_owned(),
                    bit,
                })
                .collect(),
            doubt,
            columns,
        }
    }
}
