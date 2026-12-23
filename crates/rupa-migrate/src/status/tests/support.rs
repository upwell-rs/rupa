//! The fixtures of the status tests: entries, catalogs and journals.

use rupa_core::DialectId;

use super::*;

/// An imperative entry.
pub(super) struct Imperative(pub(super) &'static Metadata);

impl MigrationInfo for Imperative {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

/// A planned entry with one script.
pub(super) struct Scripted(pub(super) &'static Metadata);

impl MigrationInfo for Scripted {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for Scripted {
    fn plan(&self) -> Plan {
        Plan::new().sql("CREATE TABLE planned (id INTEGER)\r\n")
    }
}

/// A planned entry with one script and a down script.
pub(super) struct Undone(pub(super) &'static Metadata);

impl MigrationInfo for Undone {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for Undone {
    fn plan(&self) -> Plan {
        Plan::new().sql("CREATE TABLE planned (id INTEGER)")
    }

    fn down(&self) -> Option<Plan> {
        Some(Plan::new().sql("DROP TABLE planned"))
    }
}

/// An entry of any kind, reversible or not.
pub(super) enum Entry {
    Imperative(Imperative),
    Planned(Planned<Scripted>),
    /// An imperative entry declaring a down body.
    Reversible(Imperative),
    Undone(Planned<Undone>),
    /// An imperative snapshot.
    Snapshot(Imperative),
}

impl MigrationInfo for Entry {
    fn info(&self) -> &'static Metadata {
        match self {
            Self::Imperative(entry) | Self::Reversible(entry) | Self::Snapshot(entry) => {
                entry.info()
            }
            Self::Planned(entry) => entry.info(),
            Self::Undone(entry) => entry.info(),
        }
    }

    fn planned(&self) -> Option<Plan> {
        match self {
            Self::Imperative(entry) | Self::Reversible(entry) | Self::Snapshot(entry) => {
                entry.planned()
            }
            Self::Planned(entry) => entry.planned(),
            Self::Undone(entry) => entry.planned(),
        }
    }

    fn reversal(&self) -> Reversal {
        match self {
            Self::Imperative(_) | Self::Planned(_) | Self::Snapshot(_) => Reversal::Irreversible,
            Self::Reversible(_) => Reversal::Imperative,
            Self::Undone(entry) => entry.reversal(),
        }
    }
}

pub(super) fn metadata(
    version: &'static str,
    inputs: &'static [ArtifactInput],
) -> &'static Metadata {
    Box::leak(Box::new(Metadata {
        version,
        description: "fixture",
        policy: Policy::TransactionalRequired,
        kind: MigrationKind::Incremental,
        inputs,
    }))
}

pub(super) fn imperative(version: &'static str) -> Entry {
    const INPUTS: &[ArtifactInput] = &[ArtifactInput::new("body.rs", "fn up() {}")];

    Entry::Imperative(Imperative(metadata(version, INPUTS)))
}

pub(super) fn planned(version: &'static str) -> Entry {
    Entry::Planned(Planned(Scripted(metadata(version, &[]))))
}

pub(super) fn reversible(version: &'static str) -> Entry {
    const INPUTS: &[ArtifactInput] = &[ArtifactInput::new("body.rs", "fn down() {}")];

    Entry::Reversible(Imperative(metadata(version, INPUTS)))
}

pub(super) fn undone(version: &'static str) -> Entry {
    Entry::Undone(Planned(Undone(metadata(version, &[]))))
}

pub(super) fn snapshot(version: &'static str) -> Entry {
    const INPUTS: &[ArtifactInput] = &[ArtifactInput::new("snapshot.rs", "fn up() {}")];

    Entry::Snapshot(Imperative(Box::leak(Box::new(Metadata {
        kind: MigrationKind::Snapshot,
        ..*metadata(version, INPUTS)
    }))))
}

pub(super) fn version(text: &str) -> Version {
    VersionScheme::Numbered.parse(text).expect("version")
}

pub(super) fn catalog(entries: &[Entry]) -> Catalog<'_, Entry> {
    Catalog::new("primary", VersionScheme::Numbered, entries).expect("valid catalog")
}

/// History recording `version` with the checksum `catalog` holds for it.
pub(super) fn installed(catalog: &Catalog<'_, Entry>, version: &str, rank: u64) -> HistoryEntry {
    let checksum = catalog
        .entries()
        .find(|entry| entry.version.to_string() == version)
        .map_or(Checksum::from_bytes([0; 32]), |entry| {
            entry.checksum_for(DialectId::Postgres)
        });

    HistoryEntry {
        installation_rank: rank,
        version: version.into(),
        checksum,
        provenance: Provenance::Executed,
    }
}

pub(super) fn managed(history: Vec<HistoryEntry>, attempts: Vec<Attempt>) -> Journal {
    journal(history, None, attempts)
}

pub(super) fn journal(
    history: Vec<HistoryEntry>,
    coverage: Option<Coverage>,
    attempts: Vec<Attempt>,
) -> Journal {
    Journal::Managed(Records {
        stream: "primary".into(),
        scheme: "numbered".into(),
        initialized: !history.is_empty() || coverage.is_some(),
        history,
        coverage,
        attempts,
        unfinished: None,
    })
}

pub(super) fn inspection(exclusion: Exclusion, journal: Journal) -> Inspection {
    Inspection { exclusion, journal }
}

pub(super) fn attempt(id: i64, policy: Policy) -> Attempt {
    Attempt {
        id,
        version: "2".into(),
        checksum: Checksum::from_bytes([7; 32]),
        policy,
        kind: MigrationKind::Incremental,
        direction: Direction::Up,
    }
}

pub(super) fn pending(status: &Status<'_>) -> Vec<String> {
    status
        .pending
        .iter()
        .map(|entry| entry.version.to_string())
        .collect()
}
