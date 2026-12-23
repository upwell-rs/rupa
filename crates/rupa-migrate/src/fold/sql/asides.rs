//! The relations a schema doesn't hold, such as views: SQL alters, indexes and
//! comments on them with the statements it uses for tables.

use super::super::names::{Name, Qualified};
use super::change::{Called, Change};
use crate::Engine;

/// The schema of a session's temporary relations.
pub(super) const TEMPORARY: &str = "pg_temp";

/// How long what a statement creates or drops lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifetime {
    /// Until it is dropped.
    Permanent,
    /// As long as the session or connection at most.
    Temporary,
}

impl Lifetime {
    /// `name` in the schema where what lives this long is.
    pub(super) fn placed(self, name: Qualified) -> Qualified {
        match self {
            Self::Permanent => name,
            Self::Temporary => Qualified {
                schema: Some(TEMPORARY.to_owned()),
                ..name
            },
        }
    }
}

/// Creates `name`, which a schema doesn't hold and which runs no query.
pub(super) fn aside(name: Qualified, lifetime: Lifetime) -> Change {
    Change::CreateAside {
        name: lifetime.placed(name),
        called: Called::nothing(),
    }
}

/// Relations that aren't tables of the schema: views, sequences no column
/// owns, temporary relations of any kind, which are those of the schema
/// [`TEMPORARY`], and the indexes on all of them.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Asides(Vec<Relation>);

/// A relation that isn't a table of the schema.
#[derive(Debug, Clone)]
struct Relation {
    name: Qualified,
    /// The relation of the same schema that this is an index of.
    on: Option<String>,
}

impl Relation {
    /// Whether it is the relation `name` or an index of it.
    fn belongs(&self, engine: Engine, name: Name<'_>) -> bool {
        let of = self.on.as_deref().map(|on| Name {
            name: on,
            ..self.name.table()
        });

        self.name.table().is(engine, name) || of.is_some_and(|of| of.is(engine, name))
    }
}

impl Asides {
    pub(super) const fn new() -> Self {
        Self(Vec::new())
    }

    /// Adds the relation `name`, an index of `on` if that is given.
    pub(super) fn add(&mut self, name: Qualified, on: Option<&str>) {
        self.0.push(Relation {
            name,
            on: on.map(str::to_owned),
        });
    }

    pub(super) fn names(&self) -> impl Iterator<Item = Name<'_>> {
        self.0.iter().map(|own| own.name.table())
    }

    pub(super) fn has(&self, engine: Engine, name: Name<'_>) -> bool {
        self.names().any(|own| own.is(engine, name))
    }

    /// Forgets the relation `name` and its indexes.
    pub(super) fn forget(&mut self, engine: Engine, name: Name<'_>) {
        self.0.retain(|own| !own.belongs(engine, name));
    }

    /// Gives the relation `name` the name `to`. Its indexes move with it to
    /// another schema.
    pub(super) fn rename(&mut self, engine: Engine, name: Name<'_>, to: &Qualified) {
        for own in self.0.iter_mut().filter(|own| own.belongs(engine, name)) {
            if own.name.table().is(engine, name) {
                own.name.name.clone_from(&to.name);
            } else {
                own.on = Some(to.name.clone());
            }

            own.name.schema.clone_from(&to.schema);
        }
    }

    /// Takes what lies in `schema`, which is renamed to `to` or else gone.
    pub(super) fn end_schema(&mut self, schema: Option<&str>, to: Option<&str>) {
        let inside = |own: &Relation| own.name.schema.as_deref() == schema;

        if to.is_none() {
            self.0.retain(|own| !inside(own));
        }

        for own in self.0.iter_mut().filter(|own| inside(own)) {
            own.name.schema = to.map(str::to_owned);
        }
    }

    /// Takes the names of the temporary relations that are left.
    pub(super) fn end(&mut self) -> Vec<String> {
        self.0
            .extract_if(.., |own| own.name.schema.as_deref() == Some(TEMPORARY))
            .map(|own| own.name.name)
            .collect()
    }
}
