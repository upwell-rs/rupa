//! Artifact identities: one checksum for every dialect, or, for an artifact
//! whose encoding reaches a DSL call, one per dialect, computed on first use.

use std::sync::{Arc, OnceLock};

use rupa_core::dialect::{DialectId, DynDialect};

use super::checksum::{Artifact, checksum};
use super::{Checksum, ValidationError};
use crate::{Metadata, Plan, Reversal, Version, VersionScheme};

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
    /// Computes the identity of `artifact` without lowering anything, so no
    /// dialect's lowering can fail or panic while a catalog is built.
    pub(super) fn of(
        artifact: &Artifact<'_>,
        stream: &mut Option<Arc<str>>,
    ) -> Result<Self, ValidationError> {
        let encoded = checksum(artifact, None)?;

        if !encoded.lowered {
            return Ok(Self::Fixed(encoded.checksum));
        }

        let stream = stream.get_or_insert_with(|| Arc::from(artifact.stream));

        Ok(Self::Lowered(Arc::new(Lowered {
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
    pub(crate) fn checksum_for(&self, dialect: DialectId) -> Checksum {
        match self {
            Self::Fixed(checksum) => *checksum,
            Self::Lowered(lowered) => lowered.checksum_for(dialect),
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
    stream: Arc<str>,
    scheme: VersionScheme,
    metadata: &'static Metadata,
    plan: Option<Plan>,
    reversal: Reversal,
    covers: Vec<Member>,
    digests: [OnceLock<Checksum>; 4],
}

impl Lowered {
    fn checksum_for(&self, dialect: DialectId) -> Checksum {
        let compute = || {
            let artifact = Artifact {
                stream: &self.stream,
                scheme: self.scheme,
                metadata: self.metadata,
                plan: self.plan.as_ref(),
                reversal: &self.reversal,
                covers: &self.covers,
            };

            checksum(&artifact, Some(&DynDialect::new(dialect)))
                .expect("the dialect-independent checks passed when the catalog was built")
                .checksum
        };

        match slot(dialect) {
            Some(slot) => *self.digests[slot].get_or_init(compute),
            None => compute(),
        }
    }
}

/// The cache slot of `dialect`'s digest.
fn slot(dialect: DialectId) -> Option<usize> {
    match dialect {
        DialectId::Postgres => Some(0),
        DialectId::MySql => Some(1),
        DialectId::Sqlite => Some(2),
        DialectId::Memory => Some(3),
        _ => None,
    }
}
