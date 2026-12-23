//! The checks a run makes under exclusion before it runs anything.

use rupa_core::dialect::DialectId;

use crate::status::{Recorded, Schedule, Selection};
use crate::{AdoptionError, ApplyOptions, Catalog, Covered, Error, Order, RevertTarget};

/// What an apply with `options` runs on a target that `recorded` this, after
/// checking it against the catalog with the comparison status uses: every
/// installed or covered artifact is present, unchanged and recorded once,
/// nothing pending is uncovered, and nothing pending is late unless `options`
/// permit it. Only a target that was never `initialized` may start from a
/// snapshot.
pub(crate) fn schedule<'c, E: std::error::Error, M>(
    catalog: &'c Catalog<'_, M>,
    recorded: &Recorded<'_>,
    initialized: bool,
    options: &ApplyOptions,
    dialect: DialectId,
) -> Result<Schedule<'c>, Error<E>> {
    let mut blockers = Vec::new();
    let installed = catalog.compare(recorded, dialect, &mut blockers);
    let pending: Vec<_> = catalog
        .incrementals()
        .filter(|entry| !installed.contains(&entry.version))
        .collect();
    let schedule = catalog.schedule(
        &pending,
        recorded.unfinished,
        !initialized,
        options,
        &mut blockers,
    );

    if !blockers.is_empty() {
        return Err(Error::Blocked(blockers));
    }

    Ok(schedule)
}

/// The installations a revert to `target` undoes on a target that `recorded`
/// this, after checking it against the catalog as apply does, except that
/// late artifacts never block a revert.
pub(crate) fn undo<'c, E: std::error::Error, M>(
    catalog: &'c Catalog<'_, M>,
    recorded: &Recorded<'_>,
    target: RevertTarget,
    dialect: DialectId,
) -> Result<Selection<'c>, Error<E>> {
    let mut blockers = Vec::new();

    catalog.compare(recorded, dialect, &mut blockers);
    Order::AllowLate.permit(&mut blockers);

    let selection = catalog.select(recorded, target, &mut blockers);

    if !blockers.is_empty() {
        return Err(Error::Blocked(blockers));
    }

    Ok(selection)
}

/// The incrementals an adoption through `through` covers, after checking
/// that it has a reason and covers something.
pub(crate) fn adopted<E: std::error::Error, M>(
    catalog: &Catalog<'_, M>,
    adoption: &crate::Adoption<'_>,
    dialect: DialectId,
) -> Result<Vec<Covered>, Error<E>> {
    catalog.lowerable(dialect)?;

    let members: Vec<_> = catalog
        .incrementals()
        .filter(|entry| entry.version <= adoption.through)
        .map(|entry| Covered {
            version: entry.version,
            checksum: entry.checksum_for(dialect),
        })
        .collect();

    if adoption.reason.trim().is_empty() {
        return Err(AdoptionError::MissingReason.into());
    }

    if members.is_empty() {
        return Err(AdoptionError::NothingCovered(adoption.through).into());
    }

    Ok(members)
}
