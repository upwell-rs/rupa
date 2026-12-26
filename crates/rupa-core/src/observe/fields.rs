//! The names of the fields `tracing` and `log` report.

/// The name of the field that holds the dialect.
pub(super) const DB_SYSTEM: &str = "db.system.name";
/// The name of the field that holds what a statement does.
pub(super) const DB_OPERATION: &str = "db.operation.name";
/// The name of the field that holds a statement's text.
pub(super) const DB_QUERY_TEXT: &str = "db.query.text";
/// The name of the field that holds how the work ended.
pub(super) const OUTCOME: &str = "outcome";
/// The name of the field that holds the kind of a failure.
pub(super) const ERROR_TYPE: &str = "error.type";
/// The name of the field that holds the duration.
pub(super) const ELAPSED_SECONDS: &str = "elapsed_seconds";
/// The name of the field that says whether a statement was slow.
pub(super) const SLOW: &str = "slow";
/// The name of the field that holds a savepoint's nesting.
pub(super) const DEPTH: &str = "depth";
/// The name of the field that holds the step of a transaction that failed.
pub(super) const FAILED_STEP: &str = "failed_step";
/// The name of the field that holds the stream of a migration or run.
pub(super) const STREAM: &str = "stream";
/// The name of the field that holds what a migration run does.
pub(super) const COMMAND: &str = "command";
/// The name of the field that holds a migration's version.
pub(super) const VERSION: &str = "version";
/// The name of the field that says whether a migration is applied or undone.
pub(super) const DIRECTION: &str = "direction";
/// The name of the field that holds what a schema change does.
pub(super) const KIND: &str = "kind";
