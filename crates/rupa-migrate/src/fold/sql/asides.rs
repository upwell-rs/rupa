//! The relations a schema doesn't hold, such as views: SQL alters, indexes and
//! comments on them with the statements it uses for tables.

use super::super::names::{Name, Qualified};
use super::change::Aside;
use crate::Engine;

/// The schema of a session's temporary tables.
pub(super) const TEMPORARY: &str = "pg_temp";

/// Relations that aren't tables of the schema, by name.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Asides {
    relations: Vec<Qualified>,
    /// The temporary tables of the migration so far.
    temporary: Vec<Qualified>,
}

impl Asides {
    pub(super) const fn new() -> Self {
        Self {
            relations: Vec::new(),
            temporary: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, name: Qualified, kind: Aside) {
        match kind {
            Aside::Relation => self.relations.push(name),
            Aside::Temporary => self.temporary.push(name),
        }
    }

    /// Whether `name` is a temporary table, which wins over any other.
    pub(super) fn is_temporary(&self, name: Name<'_>) -> bool {
        name.schema == Some(TEMPORARY)
            || (name.schema.is_none() && self.temporary.iter().any(|own| own.name == name.name))
    }

    /// Whether `name` is a relation that isn't a table.
    pub(super) fn has(&self, engine: Engine, name: Name<'_>) -> bool {
        self.relations
            .iter()
            .any(|own| own.table().is(engine, name))
    }

    /// Whether `name` may be a relation that isn't a table.
    pub(super) fn is_relation(&self, engine: Engine, name: Name<'_>) -> bool {
        self.relations.iter().any(|own| {
            let own = own.table();

            own.is(engine, name) || own.may_be(engine, name)
        })
    }

    /// Forgets the relation `name`, which is gone or is a table now.
    pub(super) fn forget(&mut self, engine: Engine, name: Name<'_>) {
        self.relations.retain(|own| !own.table().is(engine, name));
    }

    /// Forgets the temporary table `name`, if it is one.
    pub(super) fn drop_temporary(&mut self, name: Name<'_>) -> bool {
        let found = self.is_temporary(name);

        self.temporary.retain(|own| own.name != name.name);

        found
    }

    /// Takes the temporary tables that are left.
    pub(super) fn end(&mut self) -> Vec<Qualified> {
        std::mem::take(&mut self.temporary)
    }
}
