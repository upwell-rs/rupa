//! What a fold keeps to read SQL, beside the schema.

use std::sync::Arc;

use super::change::NewName;
use super::{Objects, Scripts};
use crate::fold::Mode;
use crate::fold::names::Name;
use crate::{DatabaseObject, Engine};

/// What the SQL so far left that isn't part of the schema.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Reader<M> {
    pub(super) objects: Objects<M>,
    /// The functions, tables, types and sequences that were renamed or moved
    /// to another schema.
    pub(super) former: Vec<Former>,
    /// Every word that made an operator, a cast or another thing a schema
    /// doesn't hold which rests on functions and types.
    pub(super) resting: Vec<String>,
    /// Whether names may stand for other things until the migration ends, so
    /// that nothing more of it can be read.
    pub(in crate::fold) opaque: bool,
    /// The temporary relations and triggers a migration left, which the
    /// sessions that ran it still have.
    pub(super) left: Vec<String>,
    /// Whether one of them may hide a known table.
    pub(super) hiding: bool,
    /// The scripts read ahead, if there are any.
    pub(super) scripts: Option<Arc<Scripts>>,
}

/// A name an expression may still have for something: SQL keeps the text as it
/// was written, and the database follows the thing itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Former {
    pub(super) name: String,
    /// What it is called now, or the schema it is in.
    pub(super) now: String,
}

impl<M> Reader<M> {
    pub(in crate::fold) const fn new() -> Self {
        Self {
            objects: Objects::new(),
            former: Vec::new(),
            resting: Vec::new(),
            opaque: false,
            left: Vec::new(),
            hiding: false,
            scripts: None,
        }
    }

    /// The objects a schema lists.
    pub(in crate::fold) fn objects(&self) -> Vec<DatabaseObject> {
        self.objects.listed()
    }

    /// Follows the column `from` of `table` to the name `to` in what names it.
    pub(in crate::fold) fn renamed_column(&mut self, table: Name<'_>, from: &str, to: &str) {
        self.objects.renamed_column(table, from, to);
    }

    /// Keeps `from` as the former name of what is `to` now, and follows it
    /// where something else names it.
    pub(in crate::fold) fn renamed(
        &mut self,
        engine: Engine,
        mode: Mode,
        from: Name<'_>,
        to: Name<'_>,
    ) {
        let now = match to.schema.filter(|_| from.schema != to.schema) {
            Some(schema) => schema,
            None => to.name,
        };

        self.objects.renamed(engine, mode, from, to);
        self.former.push(Former {
            name: from.name.to_owned(),
            now: now.to_owned(),
        });
    }
}

impl Former {
    /// The former name of what `name` was, which is `to` now.
    pub(super) fn of(name: &str, to: &NewName) -> Self {
        let (NewName::Name(now) | NewName::Schema(now)) = to;

        Self {
            name: name.to_owned(),
            now: now.clone(),
        }
    }
}
