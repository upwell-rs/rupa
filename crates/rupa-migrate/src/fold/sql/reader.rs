//! What a fold keeps to read SQL, beside the schema.

use std::sync::Arc;

use super::change::NewName;
use super::{Asides, Scripts};

/// What the SQL so far left that isn't part of the schema.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Reader {
    pub(super) asides: Asides,
    /// The functions, types and sequences that were renamed or moved to
    /// another schema.
    pub(super) former: Vec<Former>,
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

impl Reader {
    pub(in crate::fold) const fn new() -> Self {
        Self {
            asides: Asides::new(),
            former: Vec::new(),
            opaque: false,
            left: Vec::new(),
            hiding: false,
            scripts: None,
        }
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
