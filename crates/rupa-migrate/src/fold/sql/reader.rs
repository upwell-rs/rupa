//! What a fold keeps to read SQL, beside the schema.

use std::sync::Arc;

use super::change::NewName;
use super::{Asides, Scripts};
use crate::fold::names::Name;

/// What the SQL so far left that isn't part of the schema.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Reader {
    pub(super) asides: Asides,
    /// The functions, tables, types and sequences that were renamed or moved
    /// to another schema.
    pub(super) former: Vec<Former>,
    /// The functions SQL made, also those that are gone.
    pub(super) functions: Vec<Function>,
    /// Whether names may stand for other things until the migration ends, so
    /// that nothing more of it can be read.
    pub(in crate::fold) opaque: bool,
    /// The temporary relations a migration left, which the sessions that ran
    /// it still have.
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

/// A function, as far as `CASCADE` can take it along with something else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Function {
    pub(super) name: String,
    /// Every name its statement writes outside strings: the types it takes and
    /// returns, and what its defaults call.
    pub(super) names: Vec<String>,
    /// Whether it takes a type from a column with `%TYPE`, without its name.
    pub(super) copied: bool,
}

impl Reader {
    pub(in crate::fold) const fn new() -> Self {
        Self {
            asides: Asides::new(),
            former: Vec::new(),
            functions: Vec::new(),
            opaque: false,
            left: Vec::new(),
            hiding: false,
            scripts: None,
        }
    }

    /// Keeps `from` as the former name of what is `to` now.
    pub(in crate::fold) fn renamed(&mut self, from: Name<'_>, to: Name<'_>) {
        let now = match to.schema.filter(|_| from.schema != to.schema) {
            Some(schema) => schema,
            None => to.name,
        };

        self.former.push(Former {
            name: from.name.to_owned(),
            now: now.to_owned(),
        });
    }

    /// Keeps the functions `former` is of under their new name too, which an
    /// expression may write from now on.
    pub(super) fn rename_function(&mut self, former: &Former) {
        let renamed: Vec<_> = self
            .functions
            .iter()
            .filter(|own| own.name == former.name)
            .map(|own| Function {
                name: former.now.clone(),
                names: own.names.clone(),
                copied: own.copied,
            })
            .collect();

        self.functions.extend(renamed);
        self.former.push(former.clone());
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
