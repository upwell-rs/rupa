//! The constructors of [`RunError`] and the combination of a locked run with
//! its release.

use std::fmt::Debug;

use crate::{Error, RunError, Version};

impl<E: std::error::Error + 'static, M: std::error::Error + 'static, R: Default + Debug>
    RunError<E, M, R>
{
    pub(crate) fn infrastructure(source: Error<E>) -> Self {
        Self::Infrastructure {
            source,
            report: Box::default(),
            cleanup: Vec::new(),
        }
    }

    pub(crate) fn migration(version: Version, source: M) -> Self {
        Self::Migration {
            version,
            source,
            report: Box::default(),
            cleanup: Vec::new(),
        }
    }

    pub(crate) fn cleanup(&mut self, error: Error<E>) {
        match self {
            Self::Infrastructure { cleanup, .. } | Self::Migration { cleanup, .. } => {
                cleanup.push(error)
            }
        }
    }

    fn with_report(mut self, committed: R) -> Self {
        match &mut self {
            Self::Infrastructure { report, .. } | Self::Migration { report, .. } => {
                **report = committed
            }
        }

        self
    }
}

/// Combines a locked run with its release, never letting a release failure
/// replace the run's own error.
pub(crate) fn finish<
    E: std::error::Error + 'static,
    M: std::error::Error + 'static,
    R: Default + Debug,
>(
    result: Result<(), RunError<E, M, R>>,
    released: Result<(), Error<E>>,
    report: R,
) -> Result<R, RunError<E, M, R>> {
    match (result, released) {
        (Ok(()), Ok(())) => Ok(report),
        (Ok(()), Err(source)) => Err(RunError::infrastructure(source).with_report(report)),
        (Err(mut error), released) => {
            if let Err(cleanup) = released {
                error.cleanup(cleanup);
            }

            Err(error.with_report(report))
        }
    }
}
