//! What the steps so far dropped or renamed: the names nothing is known to
//! hold, and whether that is certain.

use super::names::{Name, Space};
use super::{FoldErrorKind, SchemaObject};
use crate::{DatabaseObject, Engine, ObjectKind};

/// The names that are gone from the schema, or from one table or type.
#[derive(Debug, Clone)]
pub(super) struct Graves<M> {
    gone: Vec<Gone<M>>,
    /// Whether a step may have changed more here than the fold can tell, so
    /// that a name it doesn't know is no surprise.
    pub(super) partial: bool,
}

/// A name nothing is known to hold.
#[derive(Debug, Clone)]
struct Gone<M> {
    space: Space,
    schema: Option<String>,
    name: String,
    /// How it went; `None` for a name that something may hold after all.
    end: Option<End<M>>,
}

/// The step that dropped or renamed something.
#[derive(Debug, Clone)]
pub(super) struct End<M> {
    pub(super) by: M,
    pub(super) since: u32,
    /// The new name, if it was renamed.
    pub(super) renamed: Option<String>,
    /// What it was, if not what its name is one of.
    pub(super) kind: Option<ObjectKind>,
}

impl<M: Clone> End<M> {
    /// The refusal of a step that uses `object` after this.
    pub(super) fn refuse(&self, object: SchemaObject) -> FoldErrorKind<M> {
        let by = self.by.clone();
        let object = match (object, self.kind) {
            (SchemaObject::Table { schema, name }, Some(kind)) => {
                SchemaObject::Object(Box::new(DatabaseObject {
                    schema,
                    ..DatabaseObject::new(kind, name)
                }))
            }
            (object, _) => object,
        };

        match self.renamed.clone() {
            Some(to) => FoldErrorKind::Renamed { object, to, by },
            None => FoldErrorKind::Dropped { object, by },
        }
    }
}

impl<M> Gone<M> {
    fn name(&self) -> Name<'_> {
        Name {
            space: self.space,
            schema: self.schema.as_deref(),
            name: &self.name,
        }
    }
}

impl<M> Graves<M> {
    /// Nothing is gone yet.
    pub(super) const fn new() -> Self {
        Self {
            gone: Vec::new(),
            partial: false,
        }
    }

    /// Every name that is gone.
    pub(super) fn names(&self) -> impl Iterator<Item = Name<'_>> {
        self.gone.iter().map(Gone::name)
    }

    /// How `name` went: `None` if it isn't gone, `Some(None)` if it may be
    /// there after all.
    pub(super) fn find(&self, engine: Engine, name: Name<'_>) -> Option<Option<&End<M>>> {
        self.gone
            .iter()
            .find(|gone| gone.name().is(engine, name))
            .map(|gone| gone.end.as_ref())
    }

    /// Records how `name` went, in place of what was known of it.
    pub(super) fn bury(&mut self, engine: Engine, name: Name<'_>, end: Option<End<M>>) {
        self.unbury(engine, name);
        self.gone.push(Gone {
            space: name.space,
            schema: name.schema.map(str::to_owned),
            name: name.name.to_owned(),
            end,
        });
    }

    /// Forgets that `name` was gone, since it exists again.
    pub(super) fn unbury(&mut self, engine: Engine, name: Name<'_>) {
        self.gone.retain(|gone| !gone.name().is(engine, name));
    }

    /// Makes how every name `which` picks went uncertain.
    pub(super) fn doubt(&mut self, which: impl Fn(Name<'_>) -> bool) {
        for gone in self.gone.iter_mut().filter(|gone| which(gone.name())) {
            gone.end = None;
        }
    }
}
