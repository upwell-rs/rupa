use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use crate::cursor::CursorError;
use crate::dialect::{Capability, DialectId};
use crate::ir::{AggregateFn, SourceId, TableRef, UnboundSlot};
use crate::key::KeyError;
use crate::lock::LockKey;
use crate::model::LoadError;
use crate::page::PagedError;
use crate::value::{SqlType, Value};

mod boxed;
mod decode;
mod kind;
mod row;
mod shared;
#[cfg(test)]
mod tests;

pub use boxed::DatabaseError;
pub use decode::{DecodeError, DecodeReason};
pub use kind::{ConflictKind, ConnectionKind, ConstraintKind, ErrorKind, TimeoutKind};
pub use row::{RowError, RowSource};
pub use shared::Shared;

/// Rows or an affected-row count could not be shaped into the query's result
/// type, or the query was refused before it ran ([`ResultError::Key`]).
///
/// `Clone` but not `PartialEq`: a [`RowError`] can carry the driver
/// library's error. Match on the variant instead.
#[derive(Debug, Clone, thiserror::Error)]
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
    /// A keyset-paginated query's cursor or sort keys were refused before
    /// it ran, or a page's cursor could not be written.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// A [`Paged`](crate::page::Paged) query was refused before it ran, or
    /// its total was not counted.
    #[error(transparent)]
    Paged(#[from] PagedError),
    /// A model's `#[loaded]` fields could not load.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// A prepared statement was run with fewer values than it has slots.
    #[error(transparent)]
    Unbound(#[from] UnboundSlot),
}

impl ResultError {
    /// [`ErrorKind::NotFound`] or [`ErrorKind::TooManyRows`] for those
    /// variants, [`ErrorKind::Other`] for the rest.
    pub fn kind(&self) -> ErrorKind {
        match self {
            ResultError::NotFound => ErrorKind::NotFound,
            ResultError::TooManyRows => ErrorKind::TooManyRows,
            _ => ErrorKind::Other,
        }
    }
}

/// Errors raised by a DSL function's lowering or evaluation.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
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
    /// A constant argument's node is not a constant
    /// ([`ExprNode::Const`](crate::ir::ExprNode::Const)): the call was built
    /// by hand with something else in its place.
    #[error("`{function}` takes a constant argument where the call has an expression")]
    NotConstant {
        /// The function's name.
        function: &'static str,
    },
    /// A constant argument holds a value of another type than the
    /// function's parameter.
    #[error("`{function}` was given a constant of the wrong type")]
    Constant {
        /// The function's name.
        function: &'static str,
        /// Why the value isn't the parameter's type.
        #[source]
        source: DecodeError,
    },
    /// An argument has another type than the function takes. The message
    /// names the types, never the value.
    #[error("`{function}` expects {expected:?} as argument {}, got {got:?}", .index + 1)]
    Argument {
        /// The function's name.
        function: &'static str,
        /// The argument's position, counted from 0.
        index: usize,
        /// The type the function takes.
        expected: SqlType,
        /// The type it was given.
        got: SqlType,
    },
    /// The function's evaluation failed.
    #[error("`{function}` failed")]
    Eval {
        /// The function's name.
        function: &'static str,
        /// What went wrong, shared so that the error stays `Clone`; `source()` is
        /// the error itself, so callers downcast to it.
        #[source]
        source: Shared<dyn StdError + Send + Sync>,
    },
}

impl DslError {
    /// `function` has no lowering for `dialect`.
    pub fn unsupported(function: &'static str, dialect: DialectId) -> Self {
        DslError::Unsupported { function, dialect }
    }

    /// Argument `index` (from 0) of `function` is a `value` of another type
    /// than `expected`.
    pub fn argument(
        function: &'static str,
        index: usize,
        expected: SqlType,
        value: &Value,
    ) -> Self {
        DslError::Argument {
            function,
            index,
            expected,
            got: value.sql_type(),
        }
    }

    /// `function`'s evaluation failed with `source`.
    pub fn eval(
        function: &'static str,
        source: impl Into<Box<dyn StdError + Send + Sync>>,
    ) -> Self {
        DslError::Eval {
            function,
            source: Shared::from(Arc::from(source.into())),
        }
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
    /// A streamed result (`query.execute(&tx)` on a `Portal`) is still open on the connection,
    /// and the driver can't run this statement beside it until that result
    /// is dropped or read to the end. Today every driver refuses every
    /// statement there; one whose backend can interleave them may allow
    /// some later. Not retryable as such: drop the result first, or stream on
    /// a connection of its own.
    #[error("the connection is reading a streamed result")]
    Busy,
    /// A streamed result was asked, at run time, of a connection that
    /// doesn't stream: `Blocking` (or a `SingleConnection` over it) behind
    /// an erased handle (`Database`, `BoxExecutor`, `BoxTx`) or a
    /// repository trait (`Arc<dyn Trait>`, generic code), or a sync
    /// connection under an async repository's trait, whose cursor isn't
    /// `Send`. Stream on a pool, connection or transaction of the
    /// repository's mode.
    #[error(
        "this connection can't stream rows: pools, connections and transactions stream, \
         in their own mode (`Blocking` doesn't)"
    )]
    CannotStream,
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
    /// (SQLSTATE `55P03`, of [`TimeoutKind::Lock`]).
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

impl TxError {
    /// [`TimeoutKind::Lock`] for an advisory-lock wait that ran out
    /// ([`TxError::LockTimeout`]), [`ErrorKind::Other`] for the rest.
    pub fn kind(&self) -> ErrorKind {
        match self {
            TxError::LockTimeout { .. } => ErrorKind::Timeout(TimeoutKind::Lock),
            _ => ErrorKind::Other,
        }
    }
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

/// A statement that names a column of a table it does not read. Every
/// backend checks it ([`Statement::check_sources`]) before executing, so
/// none runs the statement against a same-named column of the wrong table.
///
/// [`Statement::check_sources`]: crate::ir::Statement::check_sources
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SourceError {
    /// A column whose handle was declared for one table, used on a row
    /// source of another: `select::<User>().filter(Post::ID.eq(5))` would
    /// otherwise match `users.id`.
    #[error(
        "column `{column}` of table `{table}` is used on row source {} ({}); the statement reads {}",
        row_source.0,
        Named(sources.get(usize::from(row_source.0))),
        Listed(sources)
    )]
    ForeignColumn {
        /// The column.
        column: &'static str,
        /// The table the column's handle was declared for.
        table: TableRef,
        /// The row source the column names.
        row_source: SourceId,
        /// The statement's row sources, in order: the target of an insert,
        /// update or delete; a select's base table, then its joins.
        sources: Box<[TableRef]>,
    },
    /// An aggregate where none is allowed: in a condition on rows, a
    /// grouping key, paging, another aggregate or a write; or a window
    /// aggregate (`COUNT(*) OVER ()`) in `HAVING`.
    #[error("`{}` is not allowed in {clause}", function.name())]
    MisplacedAggregate {
        /// The aggregate's function.
        function: AggregateFn,
        /// Where it is.
        clause: Clause,
    },
    /// A grouped select that reads a column outside an aggregate, where the
    /// column is not a `GROUP BY` key and its table's primary key is not
    /// grouped either: a group has no one value for it. This is
    /// PostgreSQL's rule; SQLite and some MySQL modes would return an
    /// arbitrary row's value.
    #[error(
        "column `{column}` of row source {} is read outside an aggregate in a grouped select, but neither it nor its table's primary key is grouped by",
        row_source.0
    )]
    UngroupedColumn {
        /// The column.
        column: &'static str,
        /// The row source it names.
        row_source: SourceId,
    },
    /// A column of an enclosing statement (`.outer()`, a
    /// [`ColumnRef::depth`](crate::ir::ColumnRef::depth) above 0) where
    /// the statement is not nested that deep: a correlated subquery used as
    /// a statement of its own, or `.outer()` once too often.
    #[error(
        "column `{column}` reads the statement {depth} out, but there is no such enclosing statement"
    )]
    NoEnclosingStatement {
        /// The column.
        column: &'static str,
        /// How many statements out it reads.
        depth: u8,
    },
    /// A subquery in an insert's values or conflict assignments that reads
    /// a column of the insert: the inserted rows are not a source a
    /// subquery can read.
    #[error(
        "column `{column}` of an insert is read by a subquery in it; an insert has no row a subquery can read"
    )]
    InsertCorrelation {
        /// The column.
        column: &'static str,
    },
}

/// Where in a statement an expression is, for
/// [`SourceError::MisplacedAggregate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Clause {
    /// A select's `WHERE` condition.
    Filter,
    /// A join's `ON` condition.
    JoinCondition,
    /// A `GROUP BY` key.
    GroupBy,
    /// A `HAVING` condition.
    Having,
    /// `LIMIT` or `OFFSET`.
    Paging,
    /// The argument of another aggregate.
    Aggregate,
    /// An insert, update or delete.
    Write,
}

impl fmt::Display for Clause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Clause::Filter => "a WHERE condition",
            Clause::JoinCondition => "a join condition",
            Clause::GroupBy => "a GROUP BY key",
            Clause::Having => "a HAVING condition",
            Clause::Paging => "LIMIT or OFFSET",
            Clause::Aggregate => "another aggregate",
            Clause::Write => "an insert, update or delete",
        })
    }
}

/// A table in backticks, or the absence of one.
struct Named<'a>(Option<&'a TableRef>);

impl fmt::Display for Named<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(table) => write!(f, "`{table}`"),
            None => f.write_str("no such source"),
        }
    }
}

/// Tables in backticks, separated by commas.
struct Listed<'a>(&'a [TableRef]);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, table) in self.0.iter().enumerate() {
            if position > 0 {
                f.write_str(", ")?;
            }

            write!(f, "`{table}`")?;
        }

        Ok(())
    }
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
    /// The URL has no scheme, so no driver can be chosen for it.
    #[error("`{url}` has no scheme (expected e.g. `postgres://..` or `sqlite:..`)")]
    MissingScheme {
        /// The URL, its password redacted.
        url: String,
    },
    /// The configured driver does not accept the URL's scheme.
    #[error(
        "driver `{driver}` does not accept `{scheme}:` URLs (it accepts: {})",
        accepted.join(", ")
    )]
    SchemeNotAccepted {
        /// The configured driver.
        driver: String,
        /// The URL's scheme.
        scheme: String,
        /// The schemes the driver accepts.
        accepted: &'static [&'static str],
    },
    /// The driver's URL parser refused the URL; its error is the
    /// [`source`](StdError::source) ([`ConnectError::invalid_url`]).
    #[error("invalid database URL: {0}")]
    InvalidUrl(#[source] Box<dyn StdError + Send + Sync>),
    /// A pool setting or driver option is invalid or unknown.
    #[error("invalid database option `{key}`: {message}")]
    InvalidOption {
        /// The option's key.
        key: String,
        /// What is wrong with it.
        message: String,
    },
    /// The parser of an option refused its value; the parser's error is the
    /// source ([`ConnectError::invalid_option_value`]).
    #[error("invalid database option `{key}`: {source}")]
    InvalidOptionValue {
        /// The option's key.
        key: String,
        /// The parser's error.
        #[source]
        source: Box<dyn StdError + Send + Sync>,
    },
    /// The driver could not open its first connection.
    #[error("could not connect: {0}")]
    Connect(#[source] DatabaseError),
}

impl ConnectError {
    /// The driver's URL parser refused the URL with `source`.
    pub fn invalid_url(source: impl StdError + Send + Sync + 'static) -> Self {
        ConnectError::InvalidUrl(Box::new(source))
    }

    /// The parser of option `key` refused its value with `source`.
    pub fn invalid_option_value(
        key: impl Into<String>,
        source: impl StdError + Send + Sync + 'static,
    ) -> Self {
        ConnectError::InvalidOptionValue {
            key: key.into(),
            source: Box::new(source),
        }
    }
}

fn registered(available: &[String]) -> String {
    if available.is_empty() {
        return "none; enable a driver feature of `rupa` (sqlite, postgres, mysql, ..)".to_owned();
    }

    available.join(", ")
}
