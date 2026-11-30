use super::*;
use crate::exec::ExecError;

/// A driver error that classifies itself, as drivers do.
#[derive(Debug, thiserror::Error)]
enum FakeDriverError {
    #[error("duplicate key")]
    Duplicate,
    #[error(transparent)]
    Result(#[from] ResultError),
}

impl ExecError for FakeDriverError {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            FakeDriverError::Result(e) => Some(e),
            FakeDriverError::Duplicate => None,
        }
    }

    fn kind(&self) -> ErrorKind {
        match self {
            FakeDriverError::Duplicate => ErrorKind::UniqueViolation,
            FakeDriverError::Result(e) => e.kind(),
        }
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
        let e = Error::from(result.clone());

        assert_eq!(e.kind(), kind, "{result:?}");
        assert_eq!(e.is_not_found(), not_found, "{result:?}");
        assert_eq!(e.is_too_many_rows(), too_many, "{result:?}");
        assert_eq!(e.result_error(), Some(&result));
    }
}

#[test]
fn a_driver_error_keeps_its_kind_once_erased() {
    let duplicate = Error::new(FakeDriverError::Duplicate);
    let not_found = FakeDriverError::from(ResultError::NotFound).into_dyn_error();

    assert_eq!(duplicate.kind(), ErrorKind::UniqueViolation);
    assert!(!duplicate.is_not_found());
    assert!(matches!(
        duplicate.downcast_ref::<FakeDriverError>(),
        Some(FakeDriverError::Duplicate)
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
        assert_eq!(Error::new(e).kind(), kind, "{result:?}");
    }
}

#[test]
fn transaction_errors_map_a_lock_timeout_to_timeout() {
    let timeout = Error::from(TxError::LockTimeout {
        key: crate::lock::LockNamespace::new("stack").key(1),
    });
    let closed = Error::from(TxError::Closed);

    assert_eq!(timeout.kind(), ErrorKind::Timeout);
    assert_eq!(closed.kind(), ErrorKind::Other);
    assert!(!closed.outcome_unknown(), "raised before anything was sent");
}

#[test]
fn connect_and_dsl_errors_convert() {
    let refused = Error::from(ConnectError::Connect(Error::other("refused")));
    let bad_url = Error::from(ConnectError::InvalidUrl("nope".into()));
    let dsl = Error::from(DslError::Other("no lowering".into()));

    assert_eq!(refused.kind(), ErrorKind::Connection);
    assert_eq!(bad_url.kind(), ErrorKind::Other);
    assert!(bad_url.downcast_ref::<ConnectError>().is_some());
    assert_eq!(dsl.kind(), ErrorKind::Other);
    assert!(!dsl.outcome_unknown(), "raised before anything was sent");
    assert_eq!(dsl.to_string(), "no lowering");
}

#[test]
#[allow(deprecated)]
fn the_former_name_still_compiles() {
    let e: DynError = Error::from(ResultError::NotFound);

    assert!(e.is_not_found());
}
