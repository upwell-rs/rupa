//! Artifact identities: one checksum for every dialect, or, for an artifact
//! whose encoding reaches a DSL call, one per dialect, computed on first use.

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, OnceLock};

use rupa_core::dialect::{DialectId, DynDialect};

use super::checksum::{Artifact, checksum};
use super::{Checksum, ValidationError};
use crate::{Metadata, Plan, Reversal, Version, VersionScheme};

/// A DSL lowering panicked while an artifact's checksum on a dialect was
/// computed. The checksum stays unknown on that dialect, so no session of
/// it can record or compare the artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("migration {version}: a DSL call's lowering for {dialect:?} panicked")]
pub struct LoweringPanicked {
    /// The artifact whose lowering panicked.
    pub version: Version,
    /// The dialect it was lowered for.
    pub dialect: DialectId,
}

/// How many dialects [`slot`] caches a digest for.
pub(super) const SLOTS: usize = 4;

/// An artifact's checksum identity.
#[derive(Debug, Clone)]
pub(crate) enum Identity {
    /// The encoding reaches no DSL call, so every dialect shares one checksum.
    Fixed(Checksum),
    /// The encoding reaches a DSL call: each dialect's checksum covers that
    /// dialect's lowering only.
    Lowered(Arc<Lowered>),
}

impl Identity {
    /// Computes the identity of the artifact at `version` without lowering
    /// anything, so no dialect's lowering can fail or panic while a catalog
    /// is built.
    pub(super) fn of(
        version: Version,
        artifact: &Artifact<'_>,
        stream: &mut Option<Arc<str>>,
    ) -> Result<Self, ValidationError> {
        let encoded = checksum(artifact, None)?;

        if !encoded.lowered {
            return Ok(Self::Fixed(encoded.checksum));
        }

        let stream = stream.get_or_insert_with(|| Arc::from(artifact.stream));

        Ok(Self::Lowered(Arc::new(Lowered {
            version,
            stream: Arc::clone(stream),
            scheme: artifact.scheme,
            metadata: artifact.metadata,
            plan: artifact.plan.cloned(),
            reversal: artifact.reversal.clone(),
            covers: artifact.covers.to_vec(),
            digests: Default::default(),
        })))
    }

    /// The checksum every dialect shares, if the artifact has one.
    pub(crate) fn fixed(&self) -> Option<Checksum> {
        match self {
            Self::Fixed(checksum) => Some(*checksum),
            Self::Lowered(_) => None,
        }
    }

    /// The artifact's checksum on `dialect`.
    ///
    /// # Panics
    ///
    /// If a DSL lowering for `dialect` panicked computing it. Sessions
    /// check every entry with [`Self::try_checksum_for`] first.
    pub(crate) fn checksum_for(&self, dialect: DialectId) -> Checksum {
        self.try_checksum_for(dialect)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    /// The artifact's checksum on `dialect`, or which artifact's lowering
    /// panicked computing it.
    pub(crate) fn try_checksum_for(
        &self,
        dialect: DialectId,
    ) -> Result<Checksum, LoweringPanicked> {
        match self {
            Self::Fixed(checksum) => Ok(*checksum),
            Self::Lowered(lowered) => lowered.try_checksum_for(dialect),
        }
    }
}

/// A covered incremental, as a snapshot's coverage manifest records it.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub(crate) version: Version,
    pub(crate) identity: Identity,
}

/// What a dialect-dependent checksum is computed from, with the digests
/// computed so far. It owns copies of the entry's plan and down body, so a
/// snapshot's manifest can share it after the catalog is built.
#[derive(Debug)]
pub(crate) struct Lowered {
    version: Version,
    stream: Arc<str>,
    scheme: VersionScheme,
    metadata: &'static Metadata,
    plan: Option<Plan>,
    reversal: Reversal,
    covers: Vec<Member>,
    digests: [OnceLock<Result<Checksum, LoweringPanicked>>; SLOTS],
}

impl Lowered {
    /// Computes the checksum on `dialect` once, keeping a panicking
    /// lowering's failure too, so it is never run twice.
    fn try_checksum_for(&self, dialect: DialectId) -> Result<Checksum, LoweringPanicked> {
        match slot(dialect) {
            Some(slot) => *self.digests[slot].get_or_init(|| self.compute(dialect)),
            None => self.compute(dialect),
        }
    }

    /// Hashes the artifact with `dialect`'s lowerings. A lowering is user
    /// code returning a `Result`; only a panic in it is caught here. The
    /// unwind discards the local hasher, so nothing observes a half state.
    fn compute(&self, dialect: DialectId) -> Result<Checksum, LoweringPanicked> {
        let artifact = Artifact {
            stream: &self.stream,
            scheme: self.scheme,
            metadata: self.metadata,
            plan: self.plan.as_ref(),
            reversal: &self.reversal,
            covers: &self.covers,
        };
        let hashed = panic::catch_unwind(AssertUnwindSafe(|| {
            checksum(&artifact, Some(&DynDialect::new(dialect)))
        }));

        match hashed {
            Ok(Ok(encoded)) => Ok(encoded.checksum),
            Ok(Err(ValidationError::Lowering(covered))) => Err(covered),
            Ok(Err(error)) => {
                unreachable!(
                    "the dialect-independent checks passed when the catalog was built: {error}"
                )
            }
            Err(_) => Err(LoweringPanicked {
                version: self.version,
                dialect,
            }),
        }
    }
}

/// The cache slot of `dialect`'s digest. Every current [`DialectId`] has
/// one. `DialectId` is `#[non_exhaustive]`, so a dialect added to rupa-core
/// later has none until it is listed here: its checksum, including the
/// `catch_unwind` around its lowerings, is then recomputed on every call.
/// That is correct, only slower. `every_dialect_has_a_cache_slot` fails until
/// the new dialect is listed.
pub(super) fn slot(dialect: DialectId) -> Option<usize> {
    match dialect {
        DialectId::Postgres => Some(0),
        DialectId::MySql => Some(1),
        DialectId::Sqlite => Some(2),
        DialectId::Memory => Some(3),
        _ => None,
    }
}
