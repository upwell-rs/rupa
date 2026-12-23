use std::collections::BTreeSet;

use rupa_core::dialect::DialectId;

use super::Blocker;
use crate::{Catalog, Checksum, Coverage, CoverageSource, HistoryEntry, Unfinished, Version};

/// What a journal records of a target's migrations.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Recorded<'r> {
    /// Installed history, in installation order.
    pub(crate) history: &'r [HistoryEntry],
    /// The coverage claim, if any.
    pub(crate) coverage: Option<&'r Coverage>,
    /// The migration only some parts of which are committed, if any.
    pub(crate) unfinished: Option<&'r Unfinished>,
}

impl<M> Catalog<'_, M> {
    /// The installed and covered versions the catalog contains, adding a
    /// blocker for every installed or covered version that is missing, changed
    /// or recorded twice, for an executed snapshot that is missing or changed,
    /// for every pending incremental at or below the coverage boundary, and for
    /// every other pending one below the newest installed or covered version.
    /// An unfinished migration counts as the newest one for the others, and is
    /// itself never late: it was let run before. If it is missing or changed,
    /// that it is unfinished is a blocker too. Recorded checksums are compared
    /// with the catalog's checksums on `dialect`, the target's.
    pub(crate) fn compare(
        &self,
        recorded: &Recorded<'_>,
        dialect: DialectId,
        blockers: &mut Vec<Blocker>,
    ) -> BTreeSet<Version> {
        let Recorded {
            history,
            coverage,
            unfinished,
        } = *recorded;
        let mut installed = BTreeSet::new();
        let resumed = self.resumed(unfinished);
        let boundary = self.boundary(coverage);
        let mut newest = boundary;

        if let Some(coverage) = coverage {
            for member in &coverage.members {
                self.record(
                    &member.version,
                    member.checksum,
                    dialect,
                    &mut installed,
                    blockers,
                );
            }

            if let CoverageSource::Snapshot { checksum, .. } = coverage.source {
                self.check_snapshot(&coverage.boundary, boundary, checksum, dialect, blockers);
            }
        }

        for record in history {
            newest = newest.max(self.record(
                &record.version,
                record.checksum,
                dialect,
                &mut installed,
                blockers,
            ));
        }

        if let Some(unfinished) = unfinished {
            let known = blockers.len();

            newest = newest.max(self.record(
                &unfinished.version,
                unfinished.checksum,
                dialect,
                &mut BTreeSet::new(),
                blockers,
            ));

            if blockers.len() > known {
                blockers.push(Blocker::Unfinished(unfinished.clone()));
            }
        }

        for entry in self.incrementals() {
            let below = |bound: Option<Version>| bound.is_some_and(|bound| entry.version < bound);

            if installed.contains(&entry.version) || resumed == Some(entry.version) {
                continue;
            }

            if let Some(boundary) = boundary.filter(|boundary| entry.version <= *boundary) {
                blockers.push(Blocker::Uncovered {
                    version: entry.version,
                    boundary,
                });
            } else if below(newest) {
                blockers.push(Blocker::Late {
                    version: entry.version,
                    checksum: entry.checksum_for(dialect),
                });
            }
        }

        installed
    }

    /// The version of the `unfinished` migration, parsed under the catalog's
    /// scheme.
    pub(super) fn resumed(&self, unfinished: Option<&Unfinished>) -> Option<Version> {
        unfinished.and_then(|unfinished| self.scheme.parse(&unfinished.version).ok())
    }

    /// Whether a run goes on although its acquisition rolled back the
    /// interrupted attempts `reconciled`: there are none, or the only one is
    /// the `newest` forward attempt, and the journal tells which parts of
    /// its migration are committed.
    pub(crate) fn continues(&self, newest: Option<&Unfinished>, reconciled: &[i64]) -> bool {
        let in_parts = |newest: &Unfinished| {
            let version = self.resumed(Some(newest));

            newest.is_partial()
                || self
                    .incrementals()
                    .any(|entry| Some(entry.version) == version && entry.parts() > 1)
        };

        reconciled.is_empty()
            || newest.is_some_and(|newest| reconciled == [newest.attempt] && in_parts(newest))
    }

    /// The coverage boundary, parsed under the catalog's scheme.
    pub(crate) fn boundary(&self, coverage: Option<&Coverage>) -> Option<Version> {
        coverage.and_then(|coverage| self.scheme.parse(&coverage.boundary).ok())
    }

    /// Checks one installed or covered record against the catalog's
    /// incrementals, adding it to `installed` and returning its parsed
    /// version, which is `None` only if it does not parse.
    fn record(
        &self,
        version: &str,
        checksum: Checksum,
        dialect: DialectId,
        installed: &mut BTreeSet<Version>,
        blockers: &mut Vec<Blocker>,
    ) -> Option<Version> {
        let parsed = self.scheme.parse(version).ok();
        let entry = parsed.and_then(|parsed| self.incrementals().find(|e| e.version == parsed));
        let Some(entry) = entry else {
            blockers.push(Blocker::Missing {
                version: version.to_owned(),
                checksum,
            });

            return parsed;
        };

        if !installed.insert(entry.version) {
            blockers.push(Blocker::Duplicate(entry.version));
        }

        if entry.checksum_for(dialect) != checksum {
            blockers.push(Blocker::Changed {
                version: entry.version,
                installed: checksum,
                catalog: entry.checksum_for(dialect),
            });
        }

        parsed
    }

    /// Checks an executed snapshot, stored at `stored` with `checksum`,
    /// against the catalog's snapshot of that version.
    fn check_snapshot(
        &self,
        stored: &str,
        version: Option<Version>,
        checksum: Checksum,
        dialect: DialectId,
        blockers: &mut Vec<Blocker>,
    ) {
        let entry = self
            .snapshots()
            .find(|entry| Some(entry.version) == version);

        match entry {
            None => blockers.push(Blocker::Missing {
                version: stored.to_owned(),
                checksum,
            }),
            Some(entry) if entry.checksum_for(dialect) != checksum => {
                blockers.push(Blocker::Changed {
                    version: entry.version,
                    installed: checksum,
                    catalog: entry.checksum_for(dialect),
                })
            }
            Some(_) => {}
        }
    }
}
