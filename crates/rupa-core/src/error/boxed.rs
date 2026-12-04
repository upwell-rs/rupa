//! [`DatabaseError`]: any driver's error, boxed with its kind.

use std::error::Error as StdError;
use std::fmt;

use super::{ConnectError, ConnectionKind, DslError, ErrorKind, ResultError, TxError};
use crate::exec::ExecError;

/// The error a [`DatabaseError`] boxes (`'static`, as in a type alias).
type Inner = dyn StdError + Send + Sync;

/// A detail of the boxed error that [`DatabaseError`] forwards.
#[derive(Debug, Clone, Copy)]
enum Detail {
    Constraint,
    Table,
    Column,
}

/// Reads a [`Detail`] of the boxed error, which the function knows the type
/// of.
type DetailFn = for<'a> fn(&'a Inner, Detail) -> Option<&'a str>;

/// The [`Detail`]s of an `E` boxed as [`Inner`].
fn detail_of<E: ExecError>(inner: &Inner, detail: Detail) -> Option<&str> {
    let e = inner.downcast_ref::<E>()?;

    match detail {
        Detail::Constraint => e.constraint(),
        Detail::Table => e.table(),
        Detail::Column => e.column(),
    }
}

/// An error that is not an [`ExecError`] has no details.
fn no_detail(_: &Inner, _: Detail) -> Option<&str> {
    None
}

/// The error repositories and erased executors return: the driver's error,
/// boxed, with its [`ErrorKind`] and its [`ResultError`] kept aside, so
/// `NotFound` and constraint violations can be checked without knowing the
/// driver.
///
/// Repository methods need not return it: they require only
/// `E: From<rupa::DatabaseError>`, so an application error can wrap it (with
/// `thiserror`, `#[from] rupa::DatabaseError`). The driver's error stays reachable
/// through [`downcast_ref`](Self::downcast_ref) and
/// [`into_inner`](Self::into_inner).
///
/// [`kind`](Self::kind) classifies the error as an [`ErrorKind`] tree;
/// match a group (`ErrorKind::Constraint(_)`) unless you need the exact
/// cause, since a cause reported as `Any` today may be refined later.
///
/// ```
/// use rupa_core::{DatabaseError, ErrorKind, ResultError};
///
/// let e = DatabaseError::from(ResultError::NotFound);
///
/// assert!(e.is_not_found());
/// assert_eq!(e.kind(), ErrorKind::NotFound);
/// assert!(!e.is_retryable());
/// assert_eq!(e.constraint(), None);
/// ```
#[derive(Debug)]
pub struct DatabaseError {
    inner: Box<Inner>,
    kind: ErrorKind,
    result: Option<ResultError>,
    outcome_unknown: bool,
    detail: DetailFn,
}

impl DatabaseError {
    /// Wraps a driver error.
    pub fn new<E: ExecError>(e: E) -> Self {
        let kind = e.kind();
        let result = e.result_error().cloned();
        let outcome_unknown = e.outcome_unknown();

        Self {
            inner: Box::new(e),
            kind,
            result,
            outcome_unknown,
            detail: detail_of::<E>,
        }
    }

    /// Wraps any error that is not an executor error (a pool timeout, a
    /// configuration problem), as [`ErrorKind::Other`].
    pub fn other(e: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self {
            inner: e.into(),
            kind: ErrorKind::Other,
            result: None,
            outcome_unknown: true,
            detail: no_detail,
        }
    }

    /// What kind of failure this is, as the driver classified it.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Whether a query that expects exactly one row matched none
    /// ([`ResultError::NotFound`]).
    pub fn is_not_found(&self) -> bool {
        matches!(self.result, Some(ResultError::NotFound))
    }

    /// Whether more rows came back than the statement allows: a query that
    /// expects at most one row matched more ([`ResultError::TooManyRows`]),
    /// or the database refused a scalar subquery that yielded several
    /// (PostgreSQL's and MySQL's cardinality error, the memory backend's
    /// too). The same as `kind() == ErrorKind::TooManyRows`.
    pub fn is_too_many_rows(&self) -> bool {
        matches!(self.kind, ErrorKind::TooManyRows)
    }

    /// Whether running the transaction again may succeed: the kind is an
    /// [`ErrorKind::Conflict`] (a deadlock or a serialization failure).
    pub fn is_retryable(&self) -> bool {
        self.kind.is_retryable()
    }

    /// The constraint the failed statement broke, as the database named it.
    /// PostgreSQL reports it (natively and through sqlx); MySQL, SQLite and
    /// the memory backend do not.
    pub fn constraint(&self) -> Option<&str> {
        (self.detail)(&*self.inner, Detail::Constraint)
    }

    /// The table the error is about, where the database reports it
    /// (PostgreSQL).
    pub fn table(&self) -> Option<&str> {
        (self.detail)(&*self.inner, Detail::Table)
    }

    /// The column the error is about, where the database reports it
    /// (PostgreSQL, e.g. for a `NOT NULL` violation).
    pub fn column(&self) -> Option<&str> {
        (self.detail)(&*self.inner, Detail::Column)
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

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl StdError for DatabaseError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&*self.inner)
    }
}

impl From<ResultError> for DatabaseError {
    fn from(e: ResultError) -> Self {
        Self {
            inner: Box::new(e.clone()),
            kind: e.kind(),
            result: Some(e),
            outcome_unknown: false,
            detail: no_detail,
        }
    }
}

/// Raised before anything was sent, so the outcome is known.
impl From<TxError> for DatabaseError {
    fn from(e: TxError) -> Self {
        Self {
            kind: e.kind(),
            outcome_unknown: false,
            ..Self::other(e)
        }
    }
}

/// A connection that could not be opened keeps the driver's
/// [`ErrorKind::Connection`] or [`ErrorKind::Timeout`] kind, and is
/// [`ConnectionKind::Any`] otherwise; a configuration that names no driver
/// or is invalid is [`ErrorKind::Other`]. Every variant is raised before a
/// statement is sent, so the outcome is known: nothing ran.
impl From<ConnectError> for DatabaseError {
    fn from(e: ConnectError) -> Self {
        let kind = match &e {
            ConnectError::Connect(e) => match e.kind() {
                kind @ (ErrorKind::Connection(_) | ErrorKind::Timeout(_)) => kind,
                _ => ErrorKind::Connection(ConnectionKind::Any),
            },
            _ => ErrorKind::Other,
        };

        Self {
            kind,
            outcome_unknown: false,
            ..Self::other(e)
        }
    }
}

/// Raised while rendering, before anything was sent.
impl From<DslError> for DatabaseError {
    fn from(e: DslError) -> Self {
        Self {
            outcome_unknown: false,
            ..Self::other(e)
        }
    }
}

impl ExecError for DatabaseError {
    fn result_error(&self) -> Option<&ResultError> {
        self.result.as_ref()
    }

    fn outcome_unknown(&self) -> bool {
        self.outcome_unknown
    }

    fn kind(&self) -> ErrorKind {
        self.kind
    }

    fn constraint(&self) -> Option<&str> {
        DatabaseError::constraint(self)
    }

    fn table(&self) -> Option<&str> {
        DatabaseError::table(self)
    }

    fn column(&self) -> Option<&str> {
        DatabaseError::column(self)
    }

    fn into_error(self) -> DatabaseError {
        self
    }
}
