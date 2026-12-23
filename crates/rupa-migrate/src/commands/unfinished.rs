//! What the reports add about a migration in parts.

use crate::Status;

/// How many parts the unfinished migration has, if the catalog still holds the
/// plan it ran.
pub(super) fn total(status: &Status<'_>) -> Option<usize> {
    let left = status.unfinished.as_ref()?;

    status
        .pending
        .iter()
        .find(|entry| {
            entry.version.to_string() == left.version
                && entry.checksum_for(status.dialect) == left.checksum
        })
        .map(|entry| entry.parts())
}
