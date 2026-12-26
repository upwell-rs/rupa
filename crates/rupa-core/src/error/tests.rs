//! Tests of what the errors say of themselves: their kind, outcome, details,
//! message and source, also once a driver's error is erased.

use std::error::Error as StdError;

use super::*;
use crate::config::SqliteUrlError;
use crate::exec::ExecError;
use crate::value::{SqlType, Value};

/// A driver error that classifies itself, as drivers do.
#[derive(Debug, thiserror::Error)]
enum FakeDriverError {
    #[error("duplicate key {0}")]
    Duplicate(String),
    #[error(transparent)]
    Result(#[from] ResultError),
}

impl ExecError for FakeDriverError {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            FakeDriverError::Result(e) => Some(e),
            FakeDriverError::Duplicate(_) => None,
        }
    }

    fn kind(&self) -> ErrorKind {
        match self {
            FakeDriverError::Duplicate(_) => ErrorKind::Constraint(ConstraintKind::Unique),
            FakeDriverError::Result(e) => e.kind(),
        }
    }

    fn constraint(&self) -> Option<&str> {
        match self {
            FakeDriverError::Duplicate(constraint) => Some(constraint),
            FakeDriverError::Result(_) => None,
        }
    }

    fn table(&self) -> Option<&str> {
        matches!(self, FakeDriverError::Duplicate(_)).then_some("users")
    }
}

#[test]
fn result_errors_keep_their_kind_and_accessors() {
    let cases = [
        (ResultError::NotFound, ErrorKind::NotFound, true, false),
        (
            ResultError::TooManyRows,
            ErrorKind::TooManyRows,
            false,
            true,
        ),
        (ResultError::ShapeMismatch, ErrorKind::Other, false, false),
        (
            ResultError::Decode(DecodeError::new("bad")),
            ErrorKind::Other,
            false,
            false,
        ),
    ];

    for (result, kind, not_found, too_many) in cases {
        let e = DatabaseError::from(result.clone());

        assert_eq!(e.kind(), kind, "{result:?}");
        assert_eq!(e.is_not_found(), not_found, "{result:?}");
        assert_eq!(e.is_too_many_rows(), too_many, "{result:?}");
        assert_eq!(
            format!("{:?}", e.result_error()),
            format!("{:?}", Some(&result))
        );
    }
}

#[test]
fn a_driver_error_keeps_its_kind_once_erased() {
    let duplicate = DatabaseError::new(FakeDriverError::Duplicate("users_email_key".into()));
    let not_found = FakeDriverError::from(ResultError::NotFound).into_error();

    assert_eq!(
        duplicate.kind(),
        ErrorKind::Constraint(ConstraintKind::Unique)
    );
    assert!(!duplicate.is_not_found());
    assert!(matches!(
        duplicate.downcast_ref::<FakeDriverError>(),
        Some(FakeDriverError::Duplicate(_))
    ));

    assert_eq!(not_found.kind(), ErrorKind::NotFound);
    assert!(not_found.is_not_found());
}

/// A driver error that leaves `kind` to the default.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
struct Unclassified(#[from] ResultError);

impl ExecError for Unclassified {
    fn result_error(&self) -> Option<&ResultError> {
        Some(&self.0)
    }
}

#[test]
fn the_default_kind_comes_from_the_result_error() {
    let cases = [
        (ResultError::NotFound, ErrorKind::NotFound),
        (ResultError::TooManyRows, ErrorKind::TooManyRows),
        (ResultError::ShapeMismatch, ErrorKind::Other),
    ];

    for (result, kind) in cases {
        let e = Unclassified(result.clone());

        assert_eq!(e.kind(), kind, "{result:?}");
        assert_eq!(DatabaseError::new(e).kind(), kind, "{result:?}");
    }
}

#[test]
fn transaction_errors_map_a_lock_timeout_to_timeout() {
    let timeout = DatabaseError::from(TxError::LockTimeout {
        key: crate::lock::LockNamespace::new("stack").key(1),
    });
    let closed = DatabaseError::from(TxError::Closed);

    assert_eq!(timeout.kind(), ErrorKind::Timeout(TimeoutKind::Lock));
    assert_eq!(closed.kind(), ErrorKind::Other);
    assert!(!closed.outcome_unknown(), "raised before anything was sent");
}

#[test]
fn connect_and_dsl_errors_convert() {
    let refused = DatabaseError::from(ConnectError::Connect(DatabaseError::other("refused")));
    let timed_out = DatabaseError::from(ConnectError::Connect(DatabaseError::from(
        TxError::LockTimeout {
            key: crate::lock::LockNamespace::new("connect").key(1),
        },
    )));
    let bad_url = DatabaseError::from(ConnectError::invalid_url(SqliteUrlError::MissingPath));
    let dsl = DatabaseError::from(DslError::eval("lower", "no lowering"));
    let source = dsl
        .downcast_ref::<DslError>()
        .and_then(StdError::source)
        .expect("the evaluation error is kept as the source");

    assert_eq!(refused.kind(), ErrorKind::Connection(ConnectionKind::Any));
    assert_eq!(
        timed_out.kind(),
        ErrorKind::Timeout(TimeoutKind::Lock),
        "a connection error keeps the driver's connection or timeout kind"
    );
    assert_eq!(bad_url.kind(), ErrorKind::Other);
    assert!(bad_url.downcast_ref::<ConnectError>().is_some());
    assert_eq!(dsl.kind(), ErrorKind::Other);
    assert!(!dsl.outcome_unknown(), "raised before anything was sent");
    assert_eq!(dsl.to_string(), "`lower` failed");
    assert_eq!(source.to_string(), "no lowering");
}

#[test]
fn connect_errors_have_a_known_outcome() {
    let errors = [
        ConnectError::UnknownDriver {
            name: "oracle".into(),
            available: vec!["sqlite (sqlite)".into()],
        },
        ConnectError::UnknownScheme {
            scheme: "oracle".into(),
            available: vec!["sqlite (sqlite)".into()],
        },
        ConnectError::invalid_url(SqliteUrlError::MissingPath),
        ConnectError::InvalidOption {
            key: "max_size".into(),
            message: "not a number".into(),
        },
        ConnectError::Connect(DatabaseError::other("refused")),
    ];

    for error in errors {
        let shown = error.to_string();
        let converted = DatabaseError::from(error);

        assert!(
            !converted.outcome_unknown(),
            "`{shown}` is raised before any statement is sent"
        );
    }
}

#[test]
fn details_are_borrowed_from_the_driver_error_once_erased() {
    let duplicate = FakeDriverError::Duplicate("users_email_key".into());
    let not_found = FakeDriverError::from(ResultError::NotFound).into_error();
    let other = DatabaseError::other("refused");

    let erased = duplicate.into_error();

    assert_eq!(erased.constraint(), Some("users_email_key"));
    assert_eq!(erased.table(), Some("users"));
    assert_eq!(erased.column(), None, "the driver reports no column");
    assert_eq!(
        ExecError::constraint(&erased),
        Some("users_email_key"),
        "the ExecError methods forward"
    );

    assert_eq!(not_found.constraint(), None);
    assert_eq!(other.constraint(), None);
    assert_eq!(other.table(), None);
    assert_eq!(DatabaseError::from(ResultError::NotFound).column(), None);
}

#[test]
fn only_conflicts_are_retryable() {
    let retryable = [
        ErrorKind::Conflict(ConflictKind::Deadlock),
        ErrorKind::Conflict(ConflictKind::Serialization),
        ErrorKind::Conflict(ConflictKind::Any),
    ];
    let not_retryable = [
        ErrorKind::NotFound,
        ErrorKind::Constraint(ConstraintKind::Unique),
        ErrorKind::Connection(ConnectionKind::Closed),
        ErrorKind::Timeout(TimeoutKind::Lock),
        ErrorKind::Cancelled,
        ErrorKind::Other,
    ];

    for kind in retryable {
        assert!(kind.is_retryable(), "{kind:?}");
    }

    for kind in not_retryable {
        assert!(!kind.is_retryable(), "{kind:?}");
    }

    assert!(!DatabaseError::from(TxError::Closed).is_retryable());
}

#[test]
fn a_pool_checkout_error_says_why_it_failed() {
    let timed_out = crate::pool::CheckoutError::timed_out("timed out waiting");
    let closed = crate::pool::CheckoutError::closed("pool closed");
    let unknown = std::io::Error::other("no runtime");

    assert_eq!(timed_out.to_string(), "timed out waiting");
    assert_eq!(
        crate::pool::CheckoutError::kind_of(&timed_out),
        ErrorKind::Timeout(TimeoutKind::Pool)
    );
    assert_eq!(
        crate::pool::CheckoutError::kind_of(&closed),
        ErrorKind::Connection(ConnectionKind::Closed)
    );
    assert_eq!(
        crate::pool::CheckoutError::kind_of(&unknown),
        ErrorKind::Connection(ConnectionKind::Any)
    );
}

#[test]
fn connect_errors_keep_the_parsers_error_as_their_source() {
    let url = ConnectError::invalid_url(SqliteUrlError::MissingPath);
    let option = ConnectError::invalid_option_value("busy_timeout", SqliteUrlError::MissingPath);

    for error in [&url, &option] {
        let source = StdError::source(error).and_then(|s| s.downcast_ref::<SqliteUrlError>());

        assert_eq!(source, Some(&SqliteUrlError::MissingPath), "{error}");
    }

    assert_eq!(
        url.to_string(),
        "invalid database URL: missing database path (use `sqlite::memory:` for memory)"
    );
    assert!(
        matches!(&option, ConnectError::InvalidOptionValue { key, .. } if key == "busy_timeout")
    );
}

/// A driver error the database classified as too many rows, without a
/// result error of rupa's own: a scalar subquery's extra rows.
#[derive(Debug, thiserror::Error)]
enum SubqueryRows {
    #[error("more than one row returned by a subquery used as an expression")]
    Database,
    #[error(transparent)]
    Result(#[from] ResultError),
}

impl ExecError for SubqueryRows {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            SubqueryRows::Database => None,
            SubqueryRows::Result(e) => Some(e),
        }
    }

    fn kind(&self) -> ErrorKind {
        ErrorKind::TooManyRows
    }
}

#[test]
fn is_too_many_rows_agrees_with_the_kind() {
    let database = DatabaseError::new(SubqueryRows::Database);
    let rupa = DatabaseError::from(ResultError::TooManyRows);

    assert_eq!(database.kind(), ErrorKind::TooManyRows);
    assert!(
        database.is_too_many_rows(),
        "the database's cardinality error"
    );
    assert!(database.result_error().is_none());
    assert!(rupa.is_too_many_rows(), "rupa's own row-count check");
}

#[test]
fn an_argument_error_counts_from_one_in_its_message_and_hides_the_value() {
    let error = DslError::argument("lower", 1, SqlType::Text, &Value::I64(424242));

    assert_eq!(
        error.to_string(),
        "`lower` expects Text as argument 2, got I64"
    );
    assert!(!error.to_string().contains("424242"));
}
