//! [`Unfinished`]: how far a migration in parts got.

use crate::Checksum;

/// A migration that hasn't finished, as its newest attempt left it, and how
/// many parts of it are committed. A plan has parts if it has a
/// [`Plan::commit`](crate::Plan::commit) between operations.
///
/// The next apply continues with the first part that isn't committed. Until
/// then nothing else runs and nothing is reverted; if the migration can't
/// finish, an operator settles it by recovering `attempt`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Unfinished {
    /// The newest attempt at it, which recovery names.
    pub attempt: i64,
    /// The version, as stored.
    pub version: String,
    /// The checksum it runs.
    pub checksum: Checksum,
    /// The parts of its plan that are committed, over all attempts.
    pub parts: usize,
}

impl Unfinished {
    /// What `attempt` at `version` with `checksum` left, `parts` of it
    /// committed.
    pub const fn new(attempt: i64, version: String, checksum: Checksum, parts: usize) -> Self {
        Self {
            attempt,
            version,
            checksum,
            parts,
        }
    }

    /// Whether any part is committed. Without one, nothing of the migration
    /// is in the database, and it is as pending as before its first attempt.
    pub(crate) const fn is_partial(&self) -> bool {
        self.parts > 0
    }
}
