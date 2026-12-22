//! What a fold keeps to read SQL, beside the schema.

use std::sync::Arc;

use super::{Asides, Scripts};

/// What the SQL so far left that isn't part of the schema.
#[derive(Debug, Clone)]
pub(in crate::fold) struct Reader {
    pub(super) asides: Asides,
    /// Whether names may stand for other things until the migration ends, so
    /// that nothing more of it can be read.
    pub(in crate::fold) opaque: bool,
    /// Whether a temporary table a migration left may hide a known one, in the
    /// sessions that still have it.
    pub(super) hiding: bool,
    /// The scripts read ahead, if there are any.
    pub(super) scripts: Option<Arc<Scripts>>,
}

impl Reader {
    pub(in crate::fold) const fn new() -> Self {
        Self {
            asides: Asides::new(),
            opaque: false,
            hiding: false,
            scripts: None,
        }
    }
}
