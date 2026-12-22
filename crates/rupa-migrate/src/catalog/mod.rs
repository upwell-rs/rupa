mod checksum;
mod encode;
mod identity;

use std::fmt;

use rupa_core::dialect::{DialectId, DynDialect};
use rupa_sql::RenderError;

use checksum::Artifact;
use identity::{Identity, Member};

pub use identity::LoweringPanicked;

use crate::fold::{FoldError, PlanSource};
use crate::{
    Engine, Metadata, MigrationInfo, MigrationKind, Operation, Plan, Policy, Reversal, ScriptError,
    Version, VersionError, VersionScheme,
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

/// A catalog cannot represent a canonical immutable artifact set.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum ValidationError {
    /// Invalid explicit stream identifier.
    #[error("migration stream must be nonempty and contain no whitespace or control characters")]
    InvalidStream,
    /// The version does not follow the configured grammar.
    #[error(transparent)]
    Version(#[from] VersionError),
    /// Two artifacts of one kind claim the same version.
    #[error("duplicate migration version {0}")]
    Duplicate(Version),
    /// A snapshot with no incremental at or below its version, so nothing
    /// for it to stand for.
    #[error("snapshot {0} covers no incremental at or below its version")]
    EmptySnapshot(Version),
    /// A snapshot that declares a down body. A snapshot is never undone:
    /// the incrementals it covers never ran individually.
    #[error("snapshot {0} declares a down body; snapshots are never undone")]
    ReversibleSnapshot(Version),
    /// An invalid or duplicate logical input path.
    #[error("invalid or duplicate artifact input path {0:?}")]
    InputPath(String),
    /// A declared source contains a lone carriage return.
    #[error("artifact input {0:?} contains a lone carriage return")]
    Source(String),
    /// A planned migration whose plan or down plan has no operations, such
    /// as a truncated builder chain; recording it would make the completed
    /// plan a changed checksum wherever the empty one already ran.
    #[error("planned migration {0} has no operations")]
    EmptyPlan(String),
    /// A schema operation the session's dialect cannot express. Boxed to keep
    /// run errors small.
    #[error(transparent)]
    Schema(Box<RenderError>),
    /// A script refused by the session dialect's grammar before dispatch.
    #[error(transparent)]
    Script(#[from] ScriptError),
    /// The selected session cannot execute the artifact's policy.
    #[error("migration {0}: the session cannot execute this artifact's policy")]
    Unsupported(String),
    /// A DSL lowering panicked computing an artifact's checksum on the
    /// session's dialect.
    #[error(transparent)]
    Lowering(#[from] LoweringPanicked),
    /// A MySQL `RENAME COLUMN` of a column that a CHECK constraint other
    /// than rupa's own length check uses. MySQL cannot rename a column a
    /// check uses, and rupa rewrites only its own `length(col) = N` and
    /// `length(col) <= N` checks around the rename, never a user's. Refused
    /// at apply time before anything was sent, so nothing changed.
    #[error(
        "cannot rename column {column:?} of table {table:?} on MySQL: CHECK constraint {constraint:?} uses it; drop or rewrite that check in a native step"
    )]
    CheckedRename {
        /// The table whose column was to be renamed.
        table: String,
        /// The column's current name.
        column: String,
        /// The CHECK constraint that uses the column.
        constraint: String,
    },
    /// A native operation of another engine than the session's.
    #[error("a native {} script cannot run on a {dialect:?} session", .engine.as_str())]
    Native {
        /// The engine the script is written for.
        engine: Engine,
        /// The session's dialect.
        dialect: DialectId,
    },
    /// A step that can't follow what the migrations before it leave behind:
    /// it uses something an earlier one dropped, makes something an earlier
    /// one made, or drops a type a column still uses. Found from the catalog
    /// alone, before anything was sent. Boxed to keep run errors small.
    #[error(transparent)]
    Conflict(Box<FoldError<PlanSource>>),
}

impl From<RenderError> for ValidationError {
    fn from(error: RenderError) -> Self {
        Self::Schema(Box::new(error))
    }
}

impl From<FoldError<PlanSource>> for ValidationError {
    fn from(error: FoldError<PlanSource>) -> Self {
        Self::Conflict(Box::new(error))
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
    /// reports; never checksummed. See [`MigrationInfo::source`].
    pub source: Option<&'static str>,
    /// The exact plan of a planned entry, as checksummed and executed;
    /// `None` denotes an opaque Rust body.
    pub plan: Option<Plan>,
    /// The authored down body, as checksummed and executed by a revert.
    pub reversal: Reversal,
    identity: Identity,
    /// A snapshot's coverage manifest: every incremental at or below its
    /// version, in version order. Empty for an incremental.
    covers: Vec<Member>,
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
                identity: Identity::Fixed(Checksum([0; 32])),
                metadata,
                source: migration.source(),
                plan: migration.planned(),
                reversal: migration.reversal(),
                covers: Vec::new(),
                index,
            });
        }

        entries.sort_by_key(|e| (e.version, snapshot(e)));

        for pair in entries.windows(2) {
            if pair[0].version == pair[1].version && snapshot(&pair[0]) == snapshot(&pair[1]) {
                return Err(ValidationError::Duplicate(pair[0].version));
            }
        }

        for entry in entries.iter_mut().filter(|e| !snapshot(e)) {
            entry.identity =
                Identity::of(entry.version, &entry.artifact(stream, scheme), &mut shared)?;
            covers.push(Member {
                version: entry.version,
                identity: entry.identity.clone(),
            });
        }

        for entry in entries.iter_mut().filter(|e| snapshot(e)) {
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
    /// operation renders and can follow the migrations before it. Every entry's checksum for the engine's dialect is
    /// computed, which lowers its DSL calls for that dialect only.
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
            render(operation, dialect)?;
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
        self.entries.iter().filter(|e| !snapshot(e))
    }

    /// The snapshot entries, in version order.
    pub(crate) fn snapshots(&self) -> impl DoubleEndedIterator<Item = &CatalogEntry> {
        self.entries.iter().filter(|e| snapshot(e))
    }
}

/// Whether `entry` is a snapshot.
pub(crate) fn snapshot(entry: &CatalogEntry) -> bool {
    entry.metadata.kind == MigrationKind::Snapshot
}

impl CatalogEntry {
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
    fn artifact<'e>(&'e self, stream: &'e str, scheme: VersionScheme) -> Artifact<'e> {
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

    /// The planned down body, if the entry has one.
    pub fn down(&self) -> Option<&Plan> {
        match &self.reversal {
            Reversal::Planned(plan) => Some(plan),
            Reversal::Irreversible | Reversal::Imperative => None,
        }
    }
}

/// An operation's script exactly as apply sends it: a planned script
/// normalized and checked by `dialect`'s grammar, or a schema operation
/// rendered for it and checked by the same grammar.
pub(crate) fn render(operation: &Operation, dialect: DialectId) -> Result<String, ValidationError> {
    match operation {
        Operation::Sql(sql) => {
            let sql = normalize(sql, "planned SQL")?;

            crate::validate_script(&sql, dialect)?;

            Ok(sql)
        }
        Operation::Schema(op) => {
            let sql = rupa_sql::render_schema(op, &DynDialect::new(dialect))?;

            crate::validate_script(&sql, dialect)?;

            Ok(sql)
        }
        Operation::Native { engine, sql } => {
            native(*engine, dialect)?;

            let sql = normalize(sql, "native SQL")?;

            crate::validate_script(&sql, dialect)?;

            Ok(sql)
        }
    }
}

/// Refuses a native operation of `engine` on a `dialect` session.
pub(crate) fn native(engine: Engine, dialect: DialectId) -> Result<(), ValidationError> {
    if engine.dialect() != dialect {
        return Err(ValidationError::Native { engine, dialect });
    }

    Ok(())
}

pub(crate) fn normalize(source: &str, path: &str) -> Result<String, ValidationError> {
    let normalized = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n");
    if normalized.contains('\r') {
        return Err(ValidationError::Source(path.into()));
    }

    Ok(normalized)
}

#[cfg(test)]
mod tests;
