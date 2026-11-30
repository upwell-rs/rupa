/// What kind of failure an [`DatabaseError`](super::DatabaseError) is, for the cases
/// applications branch on. Each driver maps its own errors (SQLSTATE,
/// engine error codes) onto it, so a unique violation is
/// [`UniqueViolation`](Self::UniqueViolation) on every backend.
///
/// New kinds may be added; match with a wildcard arm. The driver's error
/// stays reachable through [`DatabaseError::downcast_ref`](super::DatabaseError::downcast_ref)
/// for anything finer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// A query that expects exactly one row matched none
    /// ([`ResultError::NotFound`](super::ResultError::NotFound)).
    NotFound,
    /// A query that expects at most one row matched more
    /// ([`ResultError::TooManyRows`](super::ResultError::TooManyRows)).
    TooManyRows,
    /// A write would duplicate a primary key or a unique key.
    UniqueViolation,
    /// A write would leave a foreign key without the row it references.
    ForeignKeyViolation,
    /// The connection failed, was closed, or could not be obtained.
    Connection,
    /// A wait ran out: a lock wait, a statement timeout, a busy database.
    Timeout,
    /// Anything else.
    Other,
}
