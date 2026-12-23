//! How long what a statement creates lives, and where it is if that isn't for
//! long.

use super::super::names::Qualified;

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
