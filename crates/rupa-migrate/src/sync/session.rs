//! [`Session`]: the driver-owned connection a sync migration runs on.

use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::schema::SchemaOp;
use rupa_core::sync::Executor;

use super::{Migration, RevertResult, apply, revert};
use crate::{
    Adoption, ApplyOptions, ApplyReport, Catalog, CatalogEntry, Coverage, Covered, Direction,
    EnumChange, Error, HistoryEntry, Inspection, Policy, Recovery, RevertTarget, RunError,
    Unfinished, VersionScheme,
};

/// Driver-owned dedicated physical migration connection.
///
/// User code receives only [`Context`](super::Context), never this control surface. Implementors
/// must atomically record transactional effects/history and retain exclusion
/// across artifact commits. Dropping an interrupted session must close its
/// connection; an unresolved durable claim must never expire automatically.
pub trait Session: Executor {
    /// The execution policies this session can honour. A catalog containing
    /// any other policy is rejected before the target is touched; a policy is
    /// never downgraded.
    const POLICIES: &'static [Policy] = &[Policy::TransactionalRequired];

    /// Acquires exclusion, validates/initializes metadata and checks
    /// outstanding attempts. Returns the interrupted transactional attempts it
    /// recorded as rolled back, after which `apply` stops with
    /// [`Error::Reconciled`] unless it can continue a migration in parts; an
    /// unresolved nontransactional attempt fails with [`Error::Uncertain`].
    fn acquire(
        &mut self,
        stream: &str,
        scheme: VersionScheme,
    ) -> Result<Vec<i64>, Error<Self::Error>>;

    /// Reads installed history without executing user code or creating metadata.
    fn history(&mut self) -> Result<Vec<HistoryEntry>, Error<Self::Error>>;

    /// Reads the target's coverage claim, if any, without executing user
    /// code or creating metadata.
    fn coverage(&mut self) -> Result<Option<Coverage>, Error<Self::Error>>;

    /// Whether the journal records a completed installation or coverage
    /// claim, even one since undone, without executing user code or creating
    /// metadata. Until it does, apply may initialize the target from a snapshot.
    fn initialized(&mut self) -> Result<bool, Error<Self::Error>>;

    /// Reads the newest forward attempt, if it neither completed nor was
    /// settled, and how many parts of its migration are committed, without
    /// executing user code or creating metadata.
    fn unfinished(&mut self) -> Result<Option<Unfinished>, Error<Self::Error>>;

    /// Reads the target's journal and whether another runner excludes it,
    /// without acquiring exclusion, writing or executing user code. Only
    /// possible on a session that owns no run.
    fn inspect(&mut self) -> Result<Inspection, Error<Self::Error>>;

    /// Durably journals an attempt of `entry` in `direction` before starting
    /// its user transaction.
    fn start_attempt(
        &mut self,
        entry: &CatalogEntry,
        direction: Direction,
    ) -> Result<i64, Error<Self::Error>>;

    /// Prepares the body of a journaled attempt under `policy` after verifying
    /// ownership: an artifact transaction, or autocommit for nontransactional work.
    fn begin_migration(&mut self, policy: Policy) -> Result<(), Error<Self::Error>>;

    /// Records that one more part of `entry` is committed and commits that
    /// with the part's effects, keeping `attempt` running. The next part
    /// starts with [`begin_migration`](Self::begin_migration). Called only
    /// for a transactional forward attempt.
    fn commit_part(&mut self, attempt: i64, entry: &CatalogEntry)
    -> Result<(), Error<Self::Error>>;

    /// Records history/completion and commits them with the artifact's
    /// effects. A completed down attempt makes the installation it undoes
    /// inactive; a completed snapshot records its coverage manifest.
    fn complete(&mut self, attempt: i64, entry: &CatalogEntry) -> Result<(), Error<Self::Error>>;

    /// Rolls back an unsuccessful body and records its failure only after
    /// acknowledgement. A nontransactional body cannot be rolled back: its
    /// attempt stays unresolved and this reports [`Error::Uncertain`].
    fn abort(&mut self, attempt: i64) -> Result<(), Error<Self::Error>>;

    /// Releases exclusion only after all transaction and attempt state is known.
    fn release(&mut self) -> Result<(), Error<Self::Error>>;

    /// Executes an authorized user script on this session's current transaction.
    fn script(&mut self, sql: &str) -> Result<(), Error<Self::Error>>;

    /// Executes schema operation `op`, rendered for this session as `sql`
    /// and checked like a user script, on this session's current
    /// transaction. Runs `sql` as a script unless the engine must adapt the
    /// operation: MySQL rewrites rupa's length checks around a
    /// `RENAME COLUMN` of a column they use.
    fn schema(&mut self, op: &SchemaOp, sql: &str) -> Result<(), Error<Self::Error>> {
        let _ = op;

        self.script(sql)
    }

    /// Changes the columns of an enum whose labels change, on an engine
    /// without enum types. Checks every column before it changes one, so a
    /// refusal leaves them all as they were. Never called on PostgreSQL,
    /// whose enum types change themselves.
    fn relabel(&mut self, change: &EnumChange) -> Result<(), Error<Self::Error>>;

    /// Runs a typed statement from a migration body, under the same
    /// authorization as its scripts, inside the attempt's transaction.
    fn user_statement(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, Self::Error>;

    /// Records an operator's `recovery` assertion under newly acquired
    /// exclusion, with `entries` as the catalog the assertion is checked
    /// against, then releases exclusion. Executes no body.
    fn recover(
        &mut self,
        stream: &str,
        scheme: VersionScheme,
        entries: &[CatalogEntry],
        recovery: &Recovery<'_>,
    ) -> Result<(), Error<Self::Error>>;

    /// Records an operator's `adoption` of an unmanaged target under newly
    /// acquired exclusion, then releases exclusion: creates the journal with
    /// the adoption event and its `members` in one transaction. Refuses a
    /// fresh or managed target. Executes no body.
    fn adopt(
        &mut self,
        stream: &str,
        scheme: VersionScheme,
        adoption: &Adoption<'_>,
        members: &[Covered],
    ) -> Result<(), Error<Self::Error>>;

    /// Marks the session unusable after a run ended without returning (a
    /// dropped future or an unwinding panic). Called from `Drop`, so it must
    /// not block or perform IO; dropping the session must then close its
    /// connection, which ends any transaction or session lock.
    fn abandon(&mut self);

    /// Applies a catalog while retaining this session for driver-level inspection.
    /// Applications normally use [`Apply::apply`](super::Apply::apply), which owns cleanup.
    fn apply<M: Migration<Self>>(
        &mut self,
        catalog: &Catalog<'_, M>,
    ) -> Result<ApplyReport, RunError<Self::Error, M::Error>>
    where
        Self: Sized,
    {
        apply(self, catalog, &ApplyOptions::DEFAULT)
    }

    /// [`Session::apply`] with per-run `options`.
    fn apply_with<M: Migration<Self>>(
        &mut self,
        catalog: &Catalog<'_, M>,
        options: &ApplyOptions,
    ) -> Result<ApplyReport, RunError<Self::Error, M::Error>>
    where
        Self: Sized,
    {
        apply(self, catalog, options)
    }

    /// Reverts installations while retaining this session for driver-level
    /// inspection. Applications normally use [`Revert::revert`](super::Revert::revert).
    fn revert<M: Migration<Self>>(
        &mut self,
        catalog: &Catalog<'_, M>,
        target: RevertTarget,
    ) -> RevertResult<Self, M>
    where
        Self: Sized,
    {
        revert(self, catalog, target)
    }
}
