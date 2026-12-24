//! [`Fetches`]: the rows a stream reads after its statement was reported.

use std::sync::Arc;

use super::info::{Operation, SqlText, StatementInfo};
use crate::dialect::DialectId;
use crate::observe::Failure;
use crate::observe::event::Event;
#[cfg(feature = "metrics")]
use crate::observe::meters;
use crate::observe::signals::{Active, Held, Signals, emit};

/// The later rows of a stream. Reading them is reported only when it fails:
/// the statement's own observation ends with its first row or batch.
pub struct Fetches(<Active as Signals>::Held<Stream>);

/// The statement of a stream.
struct Stream {
    dialect: DialectId,
    operation: Operation,
    sql: Option<Arc<str>>,
}

impl Fetches {
    /// The later rows of the statement `info` describes. `text` is what it was
    /// sent as, kept only if `info` reports it.
    pub fn of(info: StatementInfo<'_>, text: &Arc<str>) -> Self {
        Self(Active::hold(|| Stream {
            dialect: info.dialect,
            operation: info.operation,
            sql: match info.sql {
                SqlText::Fixed(_) => Some(Arc::clone(text)),
                SqlText::Runtime => None,
            },
        }))
    }

    /// What to call with the error a stream of them ends with, if it does: it
    /// reports it as [`failed`](Self::failed) does.
    pub fn on_failure<E: Failure>(mut self) -> impl FnMut(&E) {
        move |error| self.failed(error)
    }

    /// Reports that reading them failed with `error`, once: a stream ends
    /// with its first failure.
    pub fn failed<E: Failure>(&mut self, error: &E) {
        let Some(stream) = Held::take(&mut self.0) else {
            return;
        };

        let event = Event::FetchFailed {
            info: StatementInfo {
                dialect: stream.dialect,
                operation: stream.operation,
                sql: SqlText::from(stream.sql.as_deref()),
            },
            kind: error.failure_kind(),
        };

        emit::<Active>(&event);
        #[cfg(feature = "metrics")]
        meters::count(&event);
    }
}
