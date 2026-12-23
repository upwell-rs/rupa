//! The blocker of a migration only some parts of which are committed.

use super::Blocker;
use crate::Unfinished;

impl Blocker {
    /// Adds that `unfinished` blocks to `blockers`, once.
    pub(super) fn unfinished(unfinished: &Unfinished, blockers: &mut Vec<Self>) {
        let known = blockers
            .iter()
            .any(|blocker| matches!(blocker, Self::Unfinished(known) if known == unfinished));

        if !known {
            blockers.push(Self::Unfinished(unfinished.clone()));
        }
    }
}
