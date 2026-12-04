//! [`ErrorKind`] and its groups.

/// What kind of failure a [`DatabaseError`](super::DatabaseError) is, as a
/// tree: a few groups (constraints, conflicts, connections, timeouts), each
/// with the causes the backends can tell apart. Each driver maps its own
/// errors (SQLSTATE, engine error codes) onto it, so a unique violation is
/// `Constraint(ConstraintKind::Unique)` on every backend.
///
/// Every group ends in `Any`: the error is of that group, but the backend
/// did not say which cause, or rupa does not map that code to one yet.
/// Mapping a code from `Any` to a precise cause later is a refinement, not
/// a breaking change, but it changes which arm matches. So match a group as
/// a whole unless you need the exact cause:
///
/// ```
/// use rupa_core::{ConstraintKind, ErrorKind};
///
/// fn describe(kind: ErrorKind) -> &'static str {
///     match kind {
///         ErrorKind::Constraint(ConstraintKind::Unique) => "already taken",
///         ErrorKind::Constraint(_) => "invalid data",
///         ErrorKind::Conflict(_) => "try again",
///         ErrorKind::Connection(_) | ErrorKind::Timeout(_) => "unavailable",
///         _ => "failed",
///     }
/// }
///
/// assert_eq!(describe(ErrorKind::Constraint(ConstraintKind::Check)), "invalid data");
/// ```
///
/// New kinds and causes may be added, so every `match` needs a wildcard arm.
/// The driver's error stays reachable through
/// [`DatabaseError::downcast_ref`](super::DatabaseError::downcast_ref) for
/// anything finer, and the constraint, table and column a backend names come
/// from [`DatabaseError::constraint`](super::DatabaseError::constraint) and
/// its siblings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// A query that expects exactly one row matched none
    /// ([`ResultError::NotFound`](super::ResultError::NotFound)).
    NotFound,
    /// A query that expects at most one row matched more
    /// ([`ResultError::TooManyRows`](super::ResultError::TooManyRows)), or a
    /// scalar subquery yielded more than one row (the database's error).
    TooManyRows,
    /// A write would break an integrity constraint. Retrying the same write
    /// fails the same way.
    Constraint(ConstraintKind),
    /// The transaction lost to a concurrent one and was rolled back; running
    /// it again may succeed ([`is_retryable`](Self::is_retryable)).
    Conflict(ConflictKind),
    /// The connection could not be opened, was closed, or could not be
    /// obtained.
    Connection(ConnectionKind),
    /// A wait ran out: a statement, a lock, a transaction, an idle session,
    /// a connection attempt or a pool checkout.
    Timeout(TimeoutKind),
    /// The statement was cancelled on request (PostgreSQL's
    /// `pg_cancel_backend`, MySQL's `KILL QUERY`, SQLite's
    /// `sqlite3_interrupt`), not by a timeout.
    Cancelled,
    /// Anything else.
    Other,
}

impl ErrorKind {
    /// Whether running the transaction again may succeed: a
    /// [`Conflict`](Self::Conflict) (a deadlock or a serialization failure).
    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::Conflict(_))
    }
}

/// Which integrity constraint a write would break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConstraintKind {
    /// A duplicate primary key or unique key.
    Unique,
    /// A foreign key without the row it references, or a referenced row
    /// deleted or changed.
    ForeignKey,
    /// `NULL` in a `NOT NULL` column.
    NotNull,
    /// A `CHECK` constraint is false.
    Check,
    /// A PostgreSQL exclusion constraint.
    Exclusion,
    /// Another or an unreported constraint.
    Any,
}

/// Why a transaction lost to a concurrent one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConflictKind {
    /// Transactions waited on each other's locks, and this one was chosen
    /// to roll back.
    Deadlock,
    /// The transaction could not be serialized with a concurrent one
    /// (PostgreSQL's `40001`, MariaDB's snapshot isolation, a stale SQLite
    /// WAL snapshot).
    Serialization,
    /// Another or an unreported cause.
    Any,
}

/// What went wrong with the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConnectionKind {
    /// The connection could not be established: nothing listens, the
    /// server refuses new connections, or the database file cannot be
    /// opened.
    Refused,
    /// The connection was closed or lost, by the server, the network or the
    /// pool.
    Closed,
    /// The server has no room for another connection.
    TooManyConnections,
    /// The credentials were refused.
    Auth,
    /// TLS could not be set up.
    Tls,
    /// Another or an unreported cause.
    Any,
}

/// Which wait ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TimeoutKind {
    /// A statement ran longer than its timeout (PostgreSQL's
    /// `statement_timeout`, MySQL's `max_execution_time`).
    Statement,
    /// A lock was not available in time, or at once with `NOWAIT`.
    Lock,
    /// A transaction ran longer than its timeout (PostgreSQL 17's
    /// `transaction_timeout`).
    Transaction,
    /// A session sat idle inside a transaction for too long.
    IdleInTransaction,
    /// A session sat idle for too long and the server closed it.
    IdleSession,
    /// Opening a connection took too long.
    Connect,
    /// No pooled connection became free in time.
    Pool,
    /// Another or an unreported wait.
    Any,
}
