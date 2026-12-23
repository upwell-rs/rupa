//! A session that fails at a chosen step of an attempt, whatever the driver.

use rupa::core::exec::{Engine, Outcome};
use rupa::core::ir::Statement;
use rupa::core::query::Expect;
use rupa::migrate::schema::SchemaOp;
use rupa::migrate::{
    Adoption, CatalogEntry, Coverage, Covered, Direction, EnumChange, Error, HistoryEntry,
    Inspection, Policy, Recovery, Unfinished, VersionScheme,
};

/// When a step fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// It never reaches the database.
    Before,
    /// The database did it, and the runner doesn't learn so.
    After,
}

/// How a session fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Its process dies: the run unwinds.
    Death,
    /// Its connection is lost: the step and every later one fail.
    Loss,
}

/// Whether a step is the one the fault hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Works,
    Fails,
}

/// The countdown to a fault.
#[derive(Debug)]
struct Fuse {
    /// The steps of an attempt that still work.
    left: usize,
    moment: Moment,
    fault: Fault,
    lost: bool,
}

impl Fuse {
    /// Counts a step of an attempt.
    fn burn(&mut self) -> Turn {
        let turn = match self.left {
            0 => Turn::Fails,
            _ => Turn::Works,
        };

        self.left = self.left.checked_sub(1).unwrap_or(usize::MAX);

        turn
    }

    /// Fails at the chosen `moment` of the step whose `turn` it is, and always
    /// once the connection is lost.
    fn check<E: std::error::Error>(&mut self, turn: Turn, moment: Moment) -> Result<(), Error<E>> {
        if turn == Turn::Fails && self.moment == moment {
            assert!(self.fault != Fault::Death, "injected death of the process");

            self.lost = true;
        }

        self.connected()
    }

    /// Fails once the connection is lost.
    fn connected<E: std::error::Error>(&self) -> Result<(), Error<E>> {
        if self.lost {
            return Err(Error::History("injected loss of the connection".into()));
        }

        Ok(())
    }
}

/// Runs `$call` as one step of an attempt, which may fail before or after it.
macro_rules! step {
    ($session:ident, $call:expr) => {{
        let turn = $session.fuse.burn();

        $session.fuse.check(turn, Moment::Before)?;

        let done = $call?;

        $session.fuse.check(turn, Moment::After)?;

        Ok(done)
    }};
}

/// Emits the faulty session of the mode whose traits are in scope. The steps
/// of an attempt are those from its start to its completion that reach the
/// database.
macro_rules! session {
    ($mode:ty, [$($async:tt)*] [$($await:tt)*]) => {
        /// A session that works until its fault.
        #[derive(Debug)]
        pub struct Faulty<S> {
            inner: S,
            fuse: Fuse,
        }

        impl<S> Faulty<S> {
            /// `inner`, which fails with `fault` at the `moment` of step
            /// `step` of an attempt, counted from zero.
            pub const fn new(inner: S, step: usize, moment: Moment, fault: Fault) -> Self {
                Self {
                    inner,
                    fuse: Fuse {
                        left: step,
                        moment,
                        fault,
                        lost: false,
                    },
                }
            }
        }

        impl<S: Executor> Engine for Faulty<S> {
            type Mode = $mode;
        }

        impl<S: Executor> Executor for Faulty<S> {
            type Dialect = S::Dialect;
            type Error = S::Error;

            fn dialect(&self) -> &S::Dialect {
                self.inner.dialect()
            }

            $($async)* fn execute(
                &self,
                statement: &Statement,
                expect: Expect,
            ) -> Result<Outcome, S::Error> {
                self.inner.execute(statement, expect) $($await)*
            }
        }

        impl<S: Session + Send + Sync> Session for Faulty<S> {
            const POLICIES: &'static [Policy] = S::POLICIES;

            $($async)* fn acquire(&mut self, stream: &str, scheme: VersionScheme) -> Result<Vec<i64>, Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.acquire(stream, scheme) $($await)*
            }

            $($async)* fn history(&mut self) -> Result<Vec<HistoryEntry>, Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.history() $($await)*
            }

            $($async)* fn coverage(&mut self) -> Result<Option<Coverage>, Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.coverage() $($await)*
            }

            $($async)* fn initialized(&mut self) -> Result<bool, Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.initialized() $($await)*
            }

            $($async)* fn unfinished(&mut self) -> Result<Option<Unfinished>, Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.unfinished() $($await)*
            }

            $($async)* fn inspect(&mut self) -> Result<Inspection, Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.inspect() $($await)*
            }

            $($async)* fn start_attempt(&mut self, entry: &CatalogEntry, direction: Direction) -> Result<i64, Error<S::Error>> {
                step!(self, self.inner.start_attempt(entry, direction) $($await)*)
            }

            $($async)* fn begin_migration(&mut self, policy: Policy) -> Result<(), Error<S::Error>> {
                step!(self, self.inner.begin_migration(policy) $($await)*)
            }

            $($async)* fn commit_part(&mut self, attempt: i64, entry: &CatalogEntry) -> Result<(), Error<S::Error>> {
                step!(self, self.inner.commit_part(attempt, entry) $($await)*)
            }

            $($async)* fn complete(&mut self, attempt: i64, entry: &CatalogEntry) -> Result<(), Error<S::Error>> {
                step!(self, self.inner.complete(attempt, entry) $($await)*)
            }

            $($async)* fn abort(&mut self, attempt: i64) -> Result<(), Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.abort(attempt) $($await)*
            }

            $($async)* fn release(&mut self) -> Result<(), Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.release() $($await)*
            }

            $($async)* fn script(&mut self, sql: &str) -> Result<(), Error<S::Error>> {
                step!(self, self.inner.script(sql) $($await)*)
            }

            $($async)* fn schema(&mut self, op: &SchemaOp, sql: &str) -> Result<(), Error<S::Error>> {
                step!(self, self.inner.schema(op, sql) $($await)*)
            }

            $($async)* fn relabel(&mut self, change: &EnumChange) -> Result<(), Error<S::Error>> {
                step!(self, self.inner.relabel(change) $($await)*)
            }

            $($async)* fn recover(&mut self, stream: &str, scheme: VersionScheme, entries: &[CatalogEntry], recovery: &Recovery<'_>) -> Result<(), Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.recover(stream, scheme, entries, recovery) $($await)*
            }

            $($async)* fn adopt(&mut self, stream: &str, scheme: VersionScheme, adoption: &Adoption<'_>, members: &[Covered]) -> Result<(), Error<S::Error>> {
                self.fuse.connected()?;
                self.inner.adopt(stream, scheme, adoption, members) $($await)*
            }

            $($async)* fn user_statement(
                &mut self,
                statement: &Statement,
                expect: Expect,
            ) -> Result<Outcome, S::Error> {
                self.inner.user_statement(statement, expect) $($await)*
            }

            fn abandon(&mut self) {
                self.inner.abandon();
            }
        }
    };
}

/// A sync session that fails at a chosen step.
pub mod sync_faulty {
    use rupa::core::exec::Immediate;
    use rupa::migrate::sync::Session;
    use rupa::sync::Executor;

    use super::*;

    session!(Immediate, [] []);
}

/// An async session that fails at a chosen step.
pub mod async_faulty {
    use rupa::asynchronous::Executor;
    use rupa::core::exec::Awaited;
    use rupa::migrate::asynchronous::Session;

    use super::*;

    session!(Awaited, [async] [.await]);
}
