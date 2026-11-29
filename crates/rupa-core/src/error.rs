use std::error::Error as StdError;
use std::fmt;

use crate::dialect::{Capability, DialectId};
use crate::exec::ExecError;
use crate::key::KeyError;
use crate::lock::LockKey;
use crate::value::{SqlType, Value};

/// A value could not be decoded into the requested Rust type.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodeError {
    /// The column being decoded, when known.
    pub column: Option<&'static str>,
    /// What went wrong.
    pub message: String,
}

impl DecodeError {
    /// An error with `message` and no column yet.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            column: None,
            message: message.into(),
        }
    }

    /// `got` is not a value of the `expected` type.
    pub fn type_mismatch(expected: SqlType, got: &Value) -> Self {
        Self::new(format!("expected {expected:?}, got {got:?}"))
    }

    /// Attributes the error to `column`, unless it already names one.
    pub fn in_column(mut self, column: &'static str) -> Self {
        self.column.get_or_insert(column);
        self
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(column) = self.column {
            write!(f, "column `{column}`: ")?;
        }

        f.write_str(&self.message)
    }
}

impl std::error::Error for DecodeError {}

/// A driver could not produce a value from a row.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RowError {
    /// The row has fewer columns than the query projected.
    #[error("column index {index} out of range (row has {len} columns)")]
    IndexOutOfRange {
        /// The requested column.
        index: usize,
        /// The row's width.
        len: usize,
    },
    /// The driver could not read the value.
    #[error("{0}")]
    Driver(String),
}

impl RowError {
    /// Values of `ty` need a cargo feature (`chrono`, `uuid`) that is not
    /// enabled.
    pub fn not_enabled(ty: SqlType) -> Self {
        RowError::Driver(format!(
            "{ty:?} values need the `{}` feature",
            ty.feature().unwrap_or("?")
        ))
    }
}

/// Rows or an affected-row count could not be shaped into the query's result
/// type, or the query was refused before it ran ([`ResultError::Key`]).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ResultError {
    /// `T` expected exactly one row; none matched.
    #[error("expected exactly one row, found none")]
    NotFound,
    /// `T` or `Option<T>` expected at most one row; more matched.
    #[error("expected at most one row, found more")]
    TooManyRows,
    /// The executor produced rows where a count was expected, or vice versa.
    #[error("executor output does not match the query's result shape")]
    ShapeMismatch,
    /// A column could not be read.
    #[error(transparent)]
    Row(#[from] RowError),
    /// A column could not be decoded into its field type.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// A by-id key cannot identify a row of its id type (text longer than a
    /// `VarChar<N>` id), so the query was refused before it ran.
    #[error(transparent)]
    Key(#[from] KeyError),
}

/// Errors raised by a DSL function's lowering or evaluation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DslError {
    /// The function has no lowering for the dialect.
    #[error("`{function}` is not supported on dialect {dialect:?}")]
    Unsupported {
        /// The function's name.
        function: &'static str,
        /// The dialect it was rendered for.
        dialect: DialectId,
    },
    /// The function was called with the wrong number of arguments.
    #[error("`{function}` takes {expected} arguments, got {got}")]
    Arity {
        /// The function's name.
        function: &'static str,
        /// The number of arguments it takes.
        expected: usize,
        /// The number it was given.
        got: usize,
    },
    /// Any other failure.
    #[error("{0}")]
    Other(String),
}

impl DslError {
    /// `function` has no lowering for `dialect`.
    pub fn unsupported(function: &'static str, dialect: DialectId) -> Self {
        DslError::Unsupported { function, dialect }
    }
}

/// Misuse of the transaction API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TxError {
    /// A repository tried to use a transaction after commit or rollback.
    #[error("transaction context is closed")]
    Closed,
    /// Isolation level and read-only can only be set on a top-level
    /// transaction; nested transactions are savepoints.
    #[error("transaction options (isolation, read-only) cannot be set on a nested transaction")]
    OptionsOnNested,
    /// A transaction or savepoint is already open at this depth on the
    /// connection; open a nested one on the innermost transaction instead.
    #[error("a transaction is already open at this depth; nest inside the innermost one")]
    AlreadyOpen,
    /// The dialect lacks a capability the transaction needs, e.g.
    /// `NativeRls` for `try_begin_with_security`.
    #[error("dialect {dialect:?} does not support {capability:?}")]
    Unsupported {
        /// The executor's dialect.
        dialect: DialectId,
        /// The missing capability.
        capability: Capability,
    },
    /// Waiting for an advisory lock timed out: a `*_with_timeout` wait ran
    /// out, or MySQL's `GET_LOCK` gave up. A wait without a timeout that
    /// PostgreSQL's session `lock_timeout` ends is a driver error instead
    /// (SQLSTATE `55P03`; typed error kinds are #31).
    #[error("timed out waiting for advisory lock {key}")]
    LockTimeout {
        /// The lock waited for.
        key: LockKey,
    },
    /// A `*_with_timeout` wait was longer than every engine can wait:
    /// [`MAX_LOCK_TIMEOUT`](crate::lock::MAX_LOCK_TIMEOUT), PostgreSQL's
    /// `lock_timeout` limit of `i32::MAX` milliseconds (about 24.8 days).
    /// Refused before anything is sent.
    #[error("advisory lock {key}: a timeout of {timeout:?} exceeds the longest wait, {max:?}", max = crate::lock::MAX_LOCK_TIMEOUT)]
    LockTimeoutTooLong {
        /// The lock to wait for.
        key: LockKey,
        /// The timeout asked for.
        timeout: std::time::Duration,
    },
    /// The engine could not take an advisory lock and said so only by
    /// returning `NULL` (MySQL's `GET_LOCK`, e.g. when the thread is killed).
    #[error("advisory lock {key} could not be acquired")]
    LockFailed {
        /// The lock asked for.
        key: LockKey,
    },
    /// A session lock was released that this session did not hold.
    #[error("advisory lock {key} is not held by this session")]
    LockNotHeld {
        /// The lock released.
        key: LockKey,
    },
    /// An operation on this connection was cancelled (or failed) midway, so
    /// its session state is unknown: an advisory-lock operation (which locks
    /// the session holds), or an async transaction-control statement
    /// (whether a transaction or savepoint is open, or a `COMMIT` took
    /// effect). The connection must be discarded; pools do so when they
    /// recycle it.
    #[error(
        "the connection's session state (advisory locks or open transaction) is unknown after an interrupted operation; discard it"
    )]
    Poisoned,
}

/// An upsert that cannot run as written. Every backend checks it before
/// executing, so none approximates it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConflictError {
    /// The conflict target names no column.
    #[error("the conflict target names no column")]
    EmptyTarget,
    /// `do_update_set` without assignments.
    #[error("the conflict action updates no column")]
    EmptyUpdate,
    /// An update reads a column of the proposed row that the insert does
    /// not set, so its value would be the column's default.
    #[error("the conflict action reads `excluded({column})`, which the insert does not set")]
    NotInserted {
        /// The column.
        column: &'static str,
    },
    /// `excluded(..)` outside an upsert's update.
    #[error("`excluded({column})` is only valid in an upsert's update")]
    ExcludedOutsideUpsert {
        /// The column.
        column: &'static str,
    },
    /// Reporting what happened needs exactly one row.
    #[error("an upsert reports its outcome for one row, not {rows}")]
    ReportNeedsOneRow {
        /// The rows the insert has.
        rows: usize,
    },
    /// An outcome report comes back instead of `RETURNING` rows, not with
    /// them.
    #[error("an upsert reports its outcome or returns rows, not both")]
    ReportWithReturning,
    /// The dialect cannot name a constraint as the conflict target (SQLite).
    #[error("dialect {dialect:?} cannot name a constraint as the conflict target")]
    ConstraintTarget {
        /// The dialect.
        dialect: DialectId,
    },
    /// MySQL handles a conflict on any unique key and cannot be told which
    /// one, so the target must be provably the only key the row can conflict
    /// on: the relation declares its unique keys and the target is the only
    /// one besides a generated primary key the insert leaves out.
    #[error(
        "dialect {dialect:?} cannot choose the conflict target, and it is not provably the only unique key; declare the relation's unique keys"
    )]
    AmbiguousTarget {
        /// The dialect.
        dialect: DialectId,
    },
    /// MySQL applies an upsert's assignments in order, each seeing the
    /// earlier ones, where every other backend's see the existing row: an
    /// assignment reading a column an earlier one sets would differ.
    #[error(
        "an assignment reads `{column}` after an earlier one sets it, which MySQL would see updated"
    )]
    AssignmentOrder {
        /// The column.
        column: &'static str,
    },
    /// `outcome()` on a dialect that cannot tell what the upsert did: SQLite
    /// for `do_update` (inserted or updated), MySQL for any upsert (its
    /// count of 1 means inserted or left unchanged). Also a `bool` result of
    /// a MySQL `do_nothing`, which counts a skipped row 1 and would read as
    /// written. Use `affected()`.
    #[error("dialect {dialect:?} cannot tell what this upsert did; use affected()")]
    OutcomeUnknown {
        /// The dialect.
        dialect: DialectId,
    },
    /// The table has the name of the row alias MySQL's upsert reads the
    /// proposed row through (`rupa_excluded`), which would make its columns
    /// ambiguous.
    #[error("dialect {dialect:?} cannot upsert into a table named `{table}`, rupa's row alias")]
    ReservedTable {
        /// The dialect.
        dialect: DialectId,
        /// The table name.
        table: &'static str,
    },
    /// No unique key of the table matches the target (the memory backend,
    /// which knows only the primary key and declared unique keys).
    #[error("no unique key matches the conflict target")]
    UnknownTarget,
}

/// Why a [`DbConfig`](crate::config::DbConfig) could not be turned into a
/// connection pool.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConnectError {
    /// `driver` names no registered driver.
    #[error(
        "no driver named `{name}` is registered (registered: {})",
        registered(available)
    )]
    UnknownDriver {
        /// The requested name.
        name: String,
        /// Registered drivers, as `name (schemes)`.
        available: Vec<String>,
    },
    /// No registered driver accepts the URL's scheme.
    #[error(
        "no registered driver accepts `{scheme}:` URLs (registered: {})",
        registered(available)
    )]
    UnknownScheme {
        /// The URL's scheme.
        scheme: String,
        /// Registered drivers, as `name (schemes)`.
        available: Vec<String>,
    },
    /// The URL is malformed or doesn't fit the driver.
    #[error("invalid database URL: {0}")]
    InvalidUrl(String),
    /// A pool setting or driver option is invalid or unknown.
    #[error("invalid database option `{key}`: {message}")]
    InvalidOption {
        /// The option's key.
        key: String,
        /// What is wrong with it.
        message: String,
    },
    /// The driver could not open its first connection.
    #[error("could not connect: {0}")]
    Connect(#[source] DynError),
}

fn registered(available: &[String]) -> String {
    if available.is_empty() {
        return "none; enable a driver feature of `rupa` (sqlite, postgres, mysql, ..)".to_owned();
    }

    available.join(", ")
}

/// Error of an erased executor: the driver's error, boxed, plus its
/// [`ResultError`] if it was one, so `NotFound` & co. stay inspectable.
#[derive(Debug)]
pub struct DynError {
    inner: Box<dyn StdError + Send + Sync>,
    result: Option<ResultError>,
    outcome_unknown: bool,
}

impl DynError {
    /// Wraps a driver error.
    pub fn new<E: ExecError>(e: E) -> Self {
        let result = e.result_error().cloned();
        let outcome_unknown = e.outcome_unknown();
        Self {
            inner: Box::new(e),
            result,
            outcome_unknown,
        }
    }

    /// Wraps any error that is not an executor error (a pool timeout, a
    /// configuration problem).
    pub fn other(e: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self {
            inner: e.into(),
            result: None,
            outcome_unknown: true,
        }
    }

    /// The wrapped error, e.g. to downcast to the driver's error type.
    pub fn into_inner(self) -> Box<dyn StdError + Send + Sync> {
        self.inner
    }

    /// The wrapped error, by reference.
    pub fn get_ref(&self) -> &(dyn StdError + Send + Sync + 'static) {
        &*self.inner
    }

    /// The wrapped error as `T`, if it is one.
    pub fn downcast_ref<T: StdError + 'static>(&self) -> Option<&T> {
        self.inner.downcast_ref()
    }
}

impl fmt::Display for DynError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl StdError for DynError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&*self.inner)
    }
}

impl From<ResultError> for DynError {
    fn from(e: ResultError) -> Self {
        Self {
            inner: Box::new(e.clone()),
            result: Some(e),
            outcome_unknown: false,
        }
    }
}

/// Raised before anything was sent, so the outcome is known.
impl From<TxError> for DynError {
    fn from(e: TxError) -> Self {
        Self {
            outcome_unknown: false,
            ..Self::other(e)
        }
    }
}

impl ExecError for DynError {
    fn result_error(&self) -> Option<&ResultError> {
        self.result.as_ref()
    }

    fn outcome_unknown(&self) -> bool {
        self.outcome_unknown
    }

    fn into_dyn_error(self) -> DynError {
        self
    }
}
