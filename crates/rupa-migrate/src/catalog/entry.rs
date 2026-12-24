//! The entries of a [`Catalog`](super::Catalog), and their checksums.

use std::fmt;

use rupa_core::dialect::DialectId;

use super::checksum::Artifact;
use super::identity::{Identity, LoweringPanicked, Member};
use crate::{
    EntityAttributes, Metadata, MigrationKind, Plan, Policy, Reversal, SchemaEffect, Version,
    VersionScheme,
};

/// Canonical artifact encoding and digest algorithm identity. Frozen from the
/// first release: any later encoding change needs a new identity.
pub const CHECKSUM_FORMAT: &str = "rupa-artifact-v1/sha256";

/// A SHA-256 digest of the versioned canonical artifact closure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checksum([u8; 32]);

impl Checksum {
    /// Restores a digest from durable history.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Raw digest bytes for durable encoding.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }

        Ok(())
    }
}

/// Validated static metadata, checksum and numeric order for one catalog member.
///
/// Its checksum covers what runs on one dialect: see
/// [`checksum_for`](Self::checksum_for).
#[derive(Debug)]
pub struct CatalogEntry {
    /// The canonical parsed version.
    pub version: Version,
    /// Metadata retained for inspection without running the body.
    pub metadata: &'static Metadata,
    /// The logical path of the file that defines the migration, for
    /// reports; never checksummed. See [`MigrationInfo::source`](crate::MigrationInfo::source).
    pub source: Option<&'static str>,
    /// The exact plan of a planned entry, as checksummed and executed;
    /// `None` denotes an opaque Rust body.
    pub plan: Option<Plan>,
    /// The authored down body, as checksummed and executed by a revert.
    pub reversal: Reversal,
    /// Whether generating a schema reads the migration; never checksummed.
    /// See [`MigrationInfo::schema_effect`](crate::MigrationInfo::schema_effect).
    pub schema_effect: SchemaEffect,
    /// What the migration says of the generated code; never checksummed.
    /// See [`MigrationInfo::entity_attributes`](crate::MigrationInfo::entity_attributes).
    pub entity_attributes: &'static [EntityAttributes],
    pub(super) identity: Identity,
    /// A snapshot's coverage manifest: every incremental at or below its
    /// version, in version order. Empty for an incremental.
    pub(super) covers: Vec<Member>,
    #[cfg_attr(not(any(feature = "sync", feature = "async")), allow(dead_code))]
    pub(crate) index: usize,
}

/// An incremental a snapshot stands for, as the catalog defines it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Covered {
    /// The incremental's version.
    pub version: Version,
    /// The incremental's checksum.
    pub checksum: Checksum,
}

impl CatalogEntry {
    /// Whether the entry is a snapshot.
    pub(super) fn is_snapshot(&self) -> bool {
        self.metadata.kind == MigrationKind::Snapshot
    }

    /// The artifact's immutable checksum on `dialect`, which journals record
    /// and every comparison with history uses.
    ///
    /// It covers what runs on `dialect`: a DSL call is identified by its
    /// lowering for `dialect` alone, so changing another dialect's lowering
    /// never changes it. An entry whose encoding reaches no DSL call, which
    /// includes every SQL and imperative artifact, has one checksum for
    /// every dialect. A dialect-dependent checksum is computed on first use,
    /// which runs the entry's DSL lowerings for `dialect` and no other.
    ///
    /// # Panics
    ///
    /// If a DSL lowering for `dialect` panicked computing it;
    /// [`try_checksum_for`](Self::try_checksum_for) returns that as an error.
    /// Sessions check every entry with it before they use a checksum.
    pub fn checksum_for(&self, dialect: DialectId) -> Checksum {
        self.identity.checksum_for(dialect)
    }

    /// The artifact's checksum on `dialect`, as [`checksum_for`](Self::checksum_for)
    /// computes it, or the artifact and dialect whose DSL lowering panicked.
    /// The outcome is computed once per dialect and kept, so a panicking
    /// lowering never runs twice.
    pub fn try_checksum_for(&self, dialect: DialectId) -> Result<Checksum, LoweringPanicked> {
        self.identity.try_checksum_for(dialect)
    }

    /// Whether the checksum differs per dialect: the encoding reaches a DSL
    /// call, or the entry is a snapshot covering an incremental whose checksum does.
    pub fn is_dialect_dependent(&self) -> bool {
        self.identity.fixed().is_none()
    }

    /// A snapshot's coverage manifest on `dialect`: every incremental at or
    /// below its version, in version order, with its checksum on `dialect`.
    /// Part of the snapshot's checksum. Empty for an incremental.
    pub fn covers_for(
        &self,
        dialect: DialectId,
    ) -> impl ExactSizeIterator<Item = Covered> + Clone + '_ {
        self.covers.iter().map(move |member| Covered {
            version: member.version,
            checksum: member.identity.checksum_for(dialect),
        })
    }

    /// The versions a snapshot covers, in version order. Empty for an
    /// incremental.
    pub fn covered(&self) -> impl ExactSizeIterator<Item = Version> + '_ {
        self.covers.iter().map(|member| member.version)
    }

    /// What the entry's checksum is computed from.
    pub(super) fn artifact<'e>(&'e self, stream: &'e str, scheme: VersionScheme) -> Artifact<'e> {
        Artifact {
            stream,
            scheme,
            metadata: self.metadata,
            plan: self.plan.as_ref(),
            reversal: &self.reversal,
            covers: &self.covers,
        }
    }

    /// Whether the checksum covers what the body runs: a plan, or inputs
    /// the artifact declares. A scripted migration without declared inputs,
    /// as rupa-build generates it, is identified by its metadata alone, so
    /// editing its code keeps its checksum.
    pub fn body_checksummed(&self) -> bool {
        self.plan.is_some() || !self.metadata.inputs.is_empty()
    }

    /// How many transactions the up body runs in: more than one only for a
    /// transactional plan with a [`Plan::commit`] between operations.
    pub fn parts(&self) -> usize {
        match (&self.plan, self.metadata.policy) {
            (Some(plan), Policy::TransactionalRequired) => plan.parts().count(),
            _ => 1,
        }
    }

    /// The planned down body, if the entry has one.
    pub fn down(&self) -> Option<&Plan> {
        match &self.reversal {
            Reversal::Planned(plan) => Some(plan),
            Reversal::Irreversible | Reversal::Imperative => None,
        }
    }
}
