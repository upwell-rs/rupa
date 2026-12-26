//! The names of the metrics and of their labels.

/// Histogram: how long statements took.
pub(super) const STATEMENT_DURATION: &str = "rupa_statement_duration_seconds";
/// Counter: streams that failed after their first rows.
pub(super) const FETCH_FAILURES: &str = "rupa_fetch_failures_total";
/// Counter: transactions and savepoints that ended.
pub(super) const TRANSACTIONS: &str = "rupa_transactions_total";
/// Histogram: how long transactions and savepoints were open.
pub(super) const TRANSACTION_DURATION: &str = "rupa_transaction_duration_seconds";
/// Histogram: how long opening connections took.
pub(super) const CONNECTION_OPEN_DURATION: &str = "rupa_connection_open_duration_seconds";
/// Histogram: how long it took to check a connection out of a pool.
pub(super) const POOL_ACQUIRE_DURATION: &str = "rupa_pool_acquire_duration_seconds";
/// Counter: checkouts that ended because no connection was free in time.
pub(super) const POOL_TIMEOUTS: &str = "rupa_pool_timeouts_total";
/// Histogram: how long migration commands took.
pub(super) const MIGRATION_RUN_DURATION: &str = "rupa_migration_run_duration_seconds";
/// Histogram: how long single migrations took.
pub(super) const MIGRATION_DURATION: &str = "rupa_migration_duration_seconds";
/// Histogram: how long schema changes took.
pub(super) const SCHEMA_CHANGE_DURATION: &str = "rupa_schema_change_duration_seconds";

/// Label: the database's dialect.
pub(super) const DIALECT: &str = "dialect";
/// Label: what a statement does.
pub(super) const OPERATION: &str = "operation";
/// Label: how the work ended.
pub(super) const OUTCOME: &str = "outcome";
/// Label: the step of a transaction that failed, or `none`.
pub(super) const FAILED_STEP: &str = "failed_step";
/// Label: what a migration command does.
pub(super) const COMMAND: &str = "command";
/// Label: whether a migration is applied or undone.
pub(super) const DIRECTION: &str = "direction";
/// Label: whether it was a transaction or a savepoint, or what a schema
/// change does.
pub(super) const KIND: &str = "kind";
