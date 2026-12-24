//! Observing one statement: `now` and `awaited` around the call that sends
//! it.

#[cfg(feature = "async")]
use std::future::Future;
#[cfg(feature = "async")]
use std::pin::Pin;
#[cfg(feature = "async")]
use std::task::{Context, Poll, ready};
use std::time::Duration;

#[cfg(feature = "async")]
use pin_project_lite::pin_project;

use super::event::{Event, StatementEnd};
use super::running::Running;
use super::signals::{Active, Held, Signals};
use crate::dialect::DialectId;
use crate::exec::ExecError;
use crate::ir::Statement;

/// What is reported about a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatementInfo<'a> {
    /// The database's dialect.
    pub dialect: DialectId,
    /// What the statement does.
    pub operation: Operation,
    /// The statement's text, if it may be reported.
    pub sql: SqlText<'a>,
}

impl<'a> StatementInfo<'a> {
    /// Describes `statement`, sent as `sql`.
    pub fn new(dialect: DialectId, statement: &Statement, sql: SqlText<'a>) -> Self {
        Self {
            dialect,
            operation: Operation::of(statement),
            sql,
        }
    }
}

/// What a statement does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Operation {
    /// `SELECT`, which includes counting, `EXISTS` and applying a security
    /// context.
    Select,
    /// `INSERT`.
    Insert,
    /// `UPDATE`.
    Update,
    /// `DELETE`.
    Delete,
    /// Raw SQL, which rupa does not parse.
    Raw,
    /// Taking or releasing an advisory lock.
    Lock,
}

impl Operation {
    /// What `statement` does.
    pub const fn of(statement: &Statement) -> Self {
        match statement {
            Statement::Select(_)
            | Statement::Exists(_)
            | Statement::Count(_)
            | Statement::ApplySecurity(_) => Self::Select,
            Statement::Insert(_) => Self::Insert,
            Statement::Update(_) => Self::Update,
            Statement::Delete(_) => Self::Delete,
            Statement::Raw(_) => Self::Raw,
            Statement::Lock(_) => Self::Lock,
        }
    }

    /// The operation as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Raw => "raw",
            Self::Lock => "lock",
        }
    }
}

/// A statement's text, as far as it may be reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SqlText<'a> {
    /// Text fixed at compile time but for its placeholders.
    Fixed(&'a str),
    /// The text holds SQL or names made at run time, which may contain data,
    /// so it is never reported. A driver uses this for every statement its
    /// cache does not keep.
    Runtime,
}

/// `None` stands for text that may not be reported.
impl<'a> From<Option<&'a str>> for SqlText<'a> {
    fn from(sql: Option<&'a str>) -> Self {
        sql.map_or(Self::Runtime, Self::Fixed)
    }
}

/// From when on a statement counts as slow; never by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Slow(Option<Duration>);

impl Slow {
    /// Whether a statement that ran for `elapsed` is slow.
    fn includes(self, elapsed: Duration) -> bool {
        self.0.is_some_and(|threshold| elapsed >= threshold)
    }
}

/// Reads [`PoolConfig::slow_statement`](crate::config::PoolConfig::slow_statement).
impl From<Option<Duration>> for Slow {
    fn from(threshold: Option<Duration>) -> Self {
        Self(threshold)
    }
}

/// Runs `run`, which sends the statement `info` describes, and reports it. A
/// panic in `run` is reported as a cancelled statement.
#[cfg(feature = "sync")]
pub fn now<T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    run_now::<Active, _, _>(info, slow, run)
}

/// [`now`], reporting to `S`.
#[cfg(feature = "sync")]
pub(super) fn run_now<S: Signals, T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let mut observation = Observation::<S>::new(info, slow);
    let result = observation.within(run);

    observation.finish(StatementEnd::of(&result));

    result
}

/// Awaits `run`, which sends the statement `info` describes, and reports it.
///
/// The statement starts with the first poll. Dropped after that and before
/// `run` is ready, it is reported as cancelled; dropped before, nothing was
/// sent and nothing is reported.
#[cfg(feature = "async")]
pub fn awaited<T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl Future<Output = Result<T, E>>,
) -> impl Future<Output = Result<T, E>> {
    Observed::<_, Active>::new(info, slow, run)
}

#[cfg(feature = "async")]
pin_project! {
    /// The future of [`awaited`], reporting to `S`. The span is entered for
    /// each poll and never held across one.
    #[must_use = "futures do nothing unless polled"]
    pub(super) struct Observed<'a, F, S>
    where
        S: Signals,
    {
        #[pin]
        run: F,
        observation: Observation<'a, S>,
    }
}

#[cfg(feature = "async")]
impl<'a, F, S: Signals> Observed<'a, F, S> {
    /// Observes `run`.
    pub(super) fn new(info: StatementInfo<'a>, slow: Slow, run: F) -> Self {
        Self {
            run,
            observation: Observation::new(info, slow),
        }
    }
}

#[cfg(feature = "async")]
impl<T, E, F, S> Future for Observed<'_, F, S>
where
    E: ExecError,
    F: Future<Output = Result<T, E>>,
    S: Signals,
{
    type Output = Result<T, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        let result = ready!(this.observation.within(|| this.run.poll(cx)));

        this.observation.finish(StatementEnd::of(&result));

        Poll::Ready(result)
    }
}

/// One statement being observed. Dropped after it started and before it is
/// finished, it reports the statement as cancelled.
struct Observation<'a, S: Signals>(S::Held<Open<'a, S>>);

/// What an [`Observation`] keeps while something listens.
struct Open<'a, S: Signals> {
    info: StatementInfo<'a>,
    slow: Slow,
    /// `None` until the statement starts.
    running: Option<Running<S>>,
}

impl<'a, S: Signals> Observation<'a, S> {
    fn new(info: StatementInfo<'a>, slow: Slow) -> Self {
        Self(S::hold(|| Open {
            info,
            slow,
            running: None,
        }))
    }

    /// Runs a part of the statement inside its span, starting the statement
    /// if this is the first part.
    fn within<T>(&mut self, run: impl FnOnce() -> T) -> T {
        let Some(open) = self.0.get_mut() else {
            return run();
        };

        open.running
            .get_or_insert_with(|| Running::start(S::statement_span(&open.info)))
            .within(run)
    }

    /// Reports the statement if it started and was not reported yet.
    fn finish(&mut self, end: StatementEnd) {
        let Some(Open {
            info,
            slow,
            running: Some(running),
        }) = self.0.take()
        else {
            return;
        };

        running.end(|elapsed| Event::Statement {
            info,
            end,
            elapsed,
            slow: slow.includes(elapsed),
        });
    }
}

impl<S: Signals> Drop for Observation<'_, S> {
    fn drop(&mut self) {
        self.finish(StatementEnd::Cancelled);
    }
}
