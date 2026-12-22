//! What applying SQL reads of the parts of a schema.

use crate::fold::index::{IndexState, Source};
use crate::fold::parts::Value;

impl Value {
    /// The expression SQL or a plan step wrote.
    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Self::Expression(text) => Some(text),
            Self::Planned(text) => *text,
            Self::Unsaid | Self::Sequence | Self::Null => None,
        }
    }
}

impl<M> IndexState<M> {
    /// The columns the index holds beside its key.
    pub(super) fn included(&self) -> &[String] {
        match &self.source {
            Source::Read { included, .. } => included,
            Source::Planned(_) | Source::Implicit => &[],
        }
    }

    /// The columns of the key if a foreign key can rest on the index.
    pub(super) fn referable(&self) -> Option<Vec<&str>> {
        self.columns()
            .filter(|_| self.index.unique && self.index.predicate.is_none())
    }
}
