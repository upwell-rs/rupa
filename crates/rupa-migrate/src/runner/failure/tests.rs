//! The kind reported for a migration error, however deep its cause is.

use rupa_core::error::{ConflictKind, ResultError};

use super::*;
use crate::{ApplyReport, VersionScheme};

const DEADLOCK: ErrorKind = ErrorKind::Conflict(ConflictKind::Deadlock);

/// A driver's error for a deadlock.
#[derive(Debug, thiserror::Error)]
#[error("deadlock detected")]
struct Driver;

impl From<ResultError> for Driver {
    fn from(_: ResultError) -> Self {
        Self
    }
}

impl ExecError for Driver {
    fn result_error(&self) -> Option<&ResultError> {
        None
    }

    fn kind(&self) -> ErrorKind {
        DEADLOCK
    }
}

/// The error of a migration's own body.
#[derive(Debug, thiserror::Error)]
enum Body {
    #[error("a step failed")]
    Step(#[source] Error<Driver>),
    #[error(transparent)]
    Forwarded(Error<Driver>),
    #[error("the lookup failed")]
    Lookup(#[source] DatabaseError),
    #[error("the data is not ready")]
    NotReady,
}

#[test]
fn a_body_is_reported_with_the_kind_of_the_driver_error_behind_it() {
    let version = VersionScheme::Numbered.parse("1").expect("a version");
    let cases = [
        (Body::Step(Error::Database(Driver)), DEADLOCK),
        (Body::Forwarded(Error::Database(Driver)), DEADLOCK),
        (Body::Lookup(DatabaseError::new(Driver)), DEADLOCK),
        (Body::Step(Error::Busy), ErrorKind::Other),
        (Body::NotReady, ErrorKind::Other),
    ];

    for (body, kind) in cases {
        let error = RunError::<Driver, _, ApplyReport>::migration(version, body);

        assert_eq!(error.failure_kind(), kind, "{error}");
    }
}

#[test]
fn the_original_failure_decides_the_kind_not_its_cleanup() {
    let mut error = RunError::<Driver, Body, ApplyReport>::infrastructure(Error::Busy);

    error.cleanup(Error::Database(Driver));

    assert_eq!(error.failure_kind(), ErrorKind::Other);
    assert_eq!(Error::Database(Driver).failure_kind(), DEADLOCK);
}
