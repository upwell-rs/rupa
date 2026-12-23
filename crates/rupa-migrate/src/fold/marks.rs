//! The documentation and attributes migrations give to tables, columns and
//! types, kept beside the schema: they follow a rename, go with what is
//! dropped, and add up. They are also kept of what no step made.

use std::mem;

use super::names::{self, Name, Qualified, Space};
use super::{Context, FoldErrorKind};
use crate::{AttributeTarget, Engine, EntityAttributes};

/// What the migrations so far say of the code generated of one table, column,
/// type, or label or field of a type.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredAttributes {
    /// What it is of.
    pub of: DeclaredItem,
    /// The schema of the table or type, if the migrations name one.
    pub schema: Option<String>,
    /// The table or type.
    pub name: String,
    /// The column, label or field, unless it is of the whole.
    pub member: Option<String>,
    /// The documentation given last.
    pub docs: Option<String>,
    /// The attributes, in the order they were given.
    pub attributes: Vec<String>,
}

/// What [`DeclaredAttributes`] are of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeclaredItem {
    /// A table, or a column of it.
    Table,
    /// A type, or a label or field of it.
    Type,
}

impl DeclaredAttributes {
    fn name(&self) -> Name<'_> {
        Name {
            space: match self.of {
                DeclaredItem::Table => Space::Table,
                DeclaredItem::Type => Space::Type,
            },
            schema: self.schema.as_deref(),
            name: &self.name,
        }
    }

    /// Whether they are of `member` of the table or type.
    fn is_of(&self, engine: Engine, member: Option<&str>) -> bool {
        let space = match self.of {
            DeclaredItem::Table => Space::Column,
            DeclaredItem::Type => Space::Label,
        };

        match (self.member.as_deref(), member) {
            (Some(own), Some(member)) => names::same(engine, space, own, member),
            (own, member) => own == member,
        }
    }

    fn rename(&mut self, to: Name<'_>) {
        self.schema = to.schema.map(str::to_owned);
        to.name.clone_into(&mut self.name);
    }
}

/// Everything migrations said of the generated code so far.
#[derive(Debug, Clone)]
pub(super) struct Marks {
    living: Vec<DeclaredAttributes>,
    /// Those of the tables this migration dropped, which another may replace.
    gone: Vec<DeclaredAttributes>,
}

impl Marks {
    pub(super) const fn new() -> Self {
        Self {
            living: Vec::new(),
            gone: Vec::new(),
        }
    }

    /// Adds `given` to what is said of `member` of `name`.
    fn add(
        &mut self,
        engine: Engine,
        name: Name<'_>,
        member: Option<&str>,
        given: &EntityAttributes,
    ) {
        let attributes = given.attributes.iter().copied().map(str::to_owned);
        let docs = given.docs.map(str::to_owned);

        match self
            .living
            .iter_mut()
            .find(|own| own.name().is(engine, name) && own.is_of(engine, member))
        {
            Some(own) => {
                own.docs = docs.or(own.docs.take());
                own.attributes.extend(attributes);
            }
            None => self.living.push(DeclaredAttributes {
                of: match name.space {
                    Space::Type => DeclaredItem::Type,
                    _ => DeclaredItem::Table,
                },
                schema: name.schema.map(str::to_owned),
                name: name.name.to_owned(),
                member: member.map(str::to_owned),
                docs,
                attributes: attributes.collect(),
            }),
        }
    }

    /// Forgets what is said of `name`, which is made anew.
    pub(super) fn forget(&mut self, engine: Engine, name: Name<'_>) {
        self.living.retain(|own| !own.name().is(engine, name));
    }

    /// Takes along what is said of `name`, which is dropped.
    pub(super) fn drop(&mut self, engine: Engine, name: Name<'_>) {
        self.gone.extend(
            self.living
                .extract_if(.., |own| own.name().is(engine, name)),
        );
    }

    /// Follows `name` to its new name `to`.
    pub(super) fn rename(&mut self, engine: Engine, name: Name<'_>, to: Name<'_>) {
        for own in self
            .living
            .iter_mut()
            .filter(|own| own.name().is(engine, name))
        {
            own.rename(to);
        }
    }

    /// Forgets what is said of `member` of `name`.
    pub(super) fn drop_member(&mut self, engine: Engine, name: Name<'_>, member: &str) {
        self.living
            .retain(|own| !(own.name().is(engine, name) && own.is_of(engine, Some(member))));
    }

    /// Follows the member `from` of `name` to its new name `to`.
    pub(super) fn rename_member(&mut self, engine: Engine, name: Name<'_>, from: &str, to: &str) {
        for own in self
            .living
            .iter_mut()
            .filter(|own| own.name().is(engine, name) && own.is_of(engine, Some(from)))
        {
            own.member = Some(to.to_owned());
        }
    }

    /// Gives `table`, which has just taken the name of one that this migration
    /// dropped, what was said of that one and its columns, of which `has`
    /// tells those that are still there.
    pub(super) fn replace(&mut self, engine: Engine, table: Name<'_>, has: impl Fn(&str) -> bool) {
        let before: Vec<_> = self
            .gone
            .extract_if(.., |own| own.name().is(engine, table))
            .filter(|own| own.member.as_deref().is_none_or(&has))
            .collect();

        self.inherit(engine, before);
    }

    /// Ends a migration: a table it dropped is gone.
    pub(super) fn end(&mut self) {
        self.gone.clear();
    }

    /// Takes from `covered`, what the migrations a snapshot covers said, what
    /// the snapshot itself says nothing of.
    pub(super) fn adopt(&mut self, engine: Engine, covered: &Self) {
        self.inherit(engine, covered.living.iter().cloned());
    }

    fn inherit(&mut self, engine: Engine, before: impl IntoIterator<Item = DeclaredAttributes>) {
        for before in before {
            let told = self.living.iter().any(|own| {
                own.name().is(engine, before.name()) && own.is_of(engine, before.member.as_deref())
            });

            if !told {
                self.living.push(before);
            }
        }
    }
}

impl<M: Clone> Context<M> {
    /// Takes what a migration says of the generated code at this step. It is
    /// refused, as a comment is, on a table or column that is certainly not
    /// there. A type may be unknown: a composite exists on PostgreSQL only.
    pub(super) fn mark(&mut self, given: &EntityAttributes) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let (name, member) = match given.target {
            AttributeTarget::Table(table) => (Qualified::from(self.table_name(table)), None),
            AttributeTarget::Column { table, column } => {
                (Qualified::from(self.table_name(table)), Some(column))
            }
            AttributeTarget::Type(ty) => (self.type_name(ty), None),
            AttributeTarget::Member { ty, member } => (self.type_name(ty), Some(member)),
        };
        let name = match given.target {
            AttributeTarget::Table(_) | AttributeTarget::Column { .. } => name.table(),
            AttributeTarget::Type(_) | AttributeTarget::Member { .. } => name.ty(),
        };

        if name.space == Space::Type {
            if engine == Engine::Postgres || self.find_type(name).is_some() {
                self.marks.add(engine, name, member, given);
            }

            return Ok(());
        }

        if let Some(at) = self.table(name)?
            && let Some(column) = member
        {
            self.column(at, column)?;
        }

        self.marks.add(engine, name, member, given);

        Ok(())
    }

    /// Takes over what this migration's dropped table of the name `table`
    /// was said, now that another has its name.
    pub(super) fn replace_marks(&mut self, table: Name<'_>) {
        let at = self.find_table(table);
        let engine = self.engine;
        let columns = at.map(|at| &self.tables[at].columns);

        self.marks.replace(engine, table, |column| {
            columns.is_none_or(|columns| {
                columns
                    .iter()
                    .any(|own| names::same(engine, Space::Column, &own.column.name, column))
            })
        });
    }

    /// What the migrations so far say of the generated code, which this
    /// keeps no longer.
    pub(super) fn take_declared_attributes(&mut self) -> Vec<DeclaredAttributes> {
        mem::take(&mut self.marks.living)
    }
}
