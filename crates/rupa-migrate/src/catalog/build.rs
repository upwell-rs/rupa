//! [`Catalog`]: building it of a stream's migrations, and checking it.

use rupa_core::dialect::DialectId;
use rupa_sql::{RenderError, SchemaError};

use super::entry::{CatalogEntry, Checksum};
use super::identity::{Identity, Member};
use super::{ValidationError, render};
use crate::{Engine, MigrationInfo, Plan, Policy, Reversal, VersionScheme};

/// A statically typed mixed SQL/Rust catalog in one explicit stream.
#[cfg_attr(not(any(feature = "sync", feature = "async")), allow(dead_code))]
pub struct Catalog<'a, M> {
    pub(crate) stream: &'a str,
    pub(crate) scheme: VersionScheme,
    pub(crate) migrations: &'a [M],
    pub(crate) entries: Vec<CatalogEntry>,
}

impl<'a, M: MigrationInfo> Catalog<'a, M> {
    /// Validates the complete catalog without database IO or migration
    /// execution. Each snapshot's coverage manifest is derived here, from
    /// the incrementals at or below its version.
    ///
    /// No DSL call is lowered here: an entry whose encoding reaches one
    /// computes its checksum for a dialect when that dialect first asks for
    /// it, so a lowering for a dialect the project never targets cannot fail
    /// the catalog.
    pub fn new(
        stream: &'a str,
        scheme: VersionScheme,
        migrations: &'a [M],
    ) -> Result<Self, ValidationError> {
        if stream.is_empty() || stream.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ValidationError::InvalidStream);
        }

        let mut entries = Vec::with_capacity(migrations.len());
        let mut covers = Vec::new();
        let mut shared = None;

        for (index, migration) in migrations.iter().enumerate() {
            let metadata = migration.info();

            entries.push(CatalogEntry {
                version: scheme.parse(metadata.version)?,
                identity: Identity::Fixed(Checksum::from_bytes([0; 32])),
                metadata,
                source: migration.source(),
                plan: migration.planned(),
                reversal: migration.reversal(),
                schema_effect: migration.schema_effect(),
                entity_attributes: migration.entity_attributes(),
                covers: Vec::new(),
                index,
            });
        }

        entries.sort_by_key(|e| (e.version, e.is_snapshot()));

        for pair in entries.windows(2) {
            if pair[0].version == pair[1].version && pair[0].is_snapshot() == pair[1].is_snapshot()
            {
                return Err(ValidationError::Duplicate(pair[0].version));
            }
        }

        for entry in &entries {
            if entry.down().is_some_and(Plan::commits) {
                return Err(ValidationError::DownCommit(entry.version));
            }

            if entry.is_snapshot() && entry.plan.as_ref().is_some_and(Plan::commits) {
                return Err(ValidationError::SnapshotCommit(entry.version));
            }
        }

        for entry in entries.iter_mut().filter(|e| !e.is_snapshot()) {
            entry.identity =
                Identity::of(entry.version, &entry.artifact(stream, scheme), &mut shared)?;
            covers.push(Member {
                version: entry.version,
                identity: entry.identity.clone(),
            });
        }

        for entry in entries.iter_mut().filter(|e| e.is_snapshot()) {
            entry.covers = covers
                .iter()
                .filter(|covered| covered.version <= entry.version)
                .cloned()
                .collect();

            if entry.reversal != Reversal::Irreversible {
                return Err(ValidationError::ReversibleSnapshot(entry.version));
            }

            if entry.covers.is_empty() {
                return Err(ValidationError::EmptySnapshot(entry.version));
            }

            entry.identity =
                Identity::of(entry.version, &entry.artifact(stream, scheme), &mut shared)?;
        }

        Ok(Self {
            stream,
            scheme,
            migrations,
            entries,
        })
    }

    /// Checks the catalog offline against what `engine`'s sessions can
    /// execute: every kind and policy is supported, every planned script, down
    /// scripts included, passes the engine's grammar, every planned schema
    /// operation renders and can follow the migrations before it. Every
    /// entry's checksum for the engine's dialect is computed, which lowers
    /// its DSL calls for that dialect only.
    /// Apply runs the same checks before it touches a target.
    pub fn validate(&self, engine: Engine) -> Result<(), ValidationError> {
        self.check(engine.dialect(), engine.policies())
    }

    /// Rejects what a session of `dialect` honouring `policies` cannot
    /// execute: every artifact runs under a supported policy, and every
    /// planned script and schema operation must pass the dialect, and each
    /// planned step must follow the steps before it. Computes
    /// every entry's checksum for `dialect` first, so a panicking DSL
    /// lowering is an error before rendering lowers it again.
    pub(crate) fn check(
        &self,
        dialect: DialectId,
        policies: &[Policy],
    ) -> Result<(), ValidationError> {
        self.lowerable(dialect)?;

        for entry in &self.entries {
            if !policies.contains(&entry.metadata.policy) {
                return Err(ValidationError::Unsupported(entry.metadata.version.into()));
            }
        }

        for operation in self
            .entries
            .iter()
            .flat_map(|e| e.plan.iter().chain(e.down()))
            .flat_map(Plan::operations)
        {
            match render(operation, dialect) {
                Err(ValidationError::Schema(refusal)) if left_to_fold(&refusal) => {}
                rendered => drop(rendered?),
            }
        }

        if let Some(engine) = Engine::ALL.into_iter().find(|e| e.dialect() == dialect) {
            self.fold(engine, &mut Vec::new())?;
        }

        Ok(())
    }

    /// Static entries in version order, a snapshot after the incremental of
    /// its version; inspection does not run user code.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &CatalogEntry> {
        self.entries.iter()
    }
}

impl<'a, M> Catalog<'a, M> {
    /// Computes every entry's checksum on `dialect`, the boundary at which
    /// a session turns a panicking DSL lowering into an error. Every later
    /// [`CatalogEntry::checksum_for`] of the session reads what it kept.
    pub(crate) fn lowerable(&self, dialect: DialectId) -> Result<(), ValidationError> {
        for entry in &self.entries {
            entry.try_checksum_for(dialect)?;
        }

        Ok(())
    }

    /// The catalog's stream.
    pub fn stream(&self) -> &'a str {
        self.stream
    }

    /// The catalog's version scheme.
    pub fn scheme(&self) -> VersionScheme {
        self.scheme
    }

    /// The incremental entries, in version order.
    pub(crate) fn incrementals(&self) -> impl DoubleEndedIterator<Item = &CatalogEntry> {
        self.entries.iter().filter(|e| !e.is_snapshot())
    }

    /// The snapshot entries, in version order.
    pub(crate) fn snapshots(&self) -> impl DoubleEndedIterator<Item = &CatalogEntry> {
        self.entries.iter().filter(|e| e.is_snapshot())
    }
}

/// Whether only the steps before it tell if the step `refusal` is about can
/// run, which folding the catalog finds out.
fn left_to_fold(refusal: &RenderError) -> bool {
    matches!(refusal, RenderError::Schema(schema) if matches!(**schema, SchemaError::UnknownEnum { .. }))
}
