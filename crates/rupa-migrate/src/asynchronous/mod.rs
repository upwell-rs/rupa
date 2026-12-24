//! Asynchronous migration execution, with the same names as
//! `sync`; the import selects the mode. Futures are `Send` and
//! unboxed.

#[cfg(feature = "sync")]
mod blocking;

use rupa_core::asynchronous::Executor;

mod run;
mod session;

pub use run::{Adopt, Apply, Inspect, Recover, Revert};
pub use session::Session;

use crate::route::Route;
use crate::runner::mode;
use crate::{ApplyReport, CatalogEntry, MigrationInfo, Plan, RevertReport, RunError, Warning};

/// Exclusive awaited query/script access without transaction, connection or lock escape hatches.
pub struct Context<'a, S: Session> {
    pub(crate) session: futures_util::lock::Mutex<&'a mut S>,
    /// The checksummed plan of the running direction, if the entry is planned.
    pub(crate) plan: Option<&'a Plan>,
    /// Set by the default [`Migration::down`]: the entry declared a down
    /// body its impl does not provide.
    pub(crate) missing_down: bool,
    /// The attempt that runs it.
    pub(crate) attempt: i64,
    /// The migration that runs.
    pub(crate) entry: &'a CatalogEntry,
    /// The parts of its plan that are committed.
    pub(crate) committed: usize,
    /// What its steps did differently than written.
    pub(crate) warnings: Vec<Warning>,
    /// The enums and their columns as the plans before the next step left
    /// them.
    pub(crate) route: Route,
}

/// A compiled async migration body. Its error remains statically typed.
pub trait Migration<S: Session>: MigrationInfo {
    /// Application error, preserving its driver/session cause.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Runs forward changes using the selected session, without automatic retries.
    fn up(
        &self,
        context: &mut Context<'_, S>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Undoes [`up`](Self::up), without automatic retries. A revert calls it
    /// only for an entry whose [`MigrationInfo::reversal`] is
    /// [`Reversal::Imperative`](crate::Reversal::Imperative), which rupa-build
    /// declares when the impl defines `down`. Without an override, such a
    /// revert fails with [`Error::MissingDown`](crate::Error::MissingDown) and rolls back.
    fn down(
        &self,
        context: &mut Context<'_, S>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        context.missing_down = true;

        async { Ok(()) }
    }
}

/// What applying a catalog of `M` on session `S` returns.
pub type ApplyResult<S, M> =
    Result<ApplyReport, RunError<<S as Executor>::Error, <M as Migration<S>>::Error>>;

/// What reverting a catalog of `M` on session `S` returns.
pub type RevertResult<S, M> = Result<
    RevertReport,
    RunError<<S as Executor>::Error, <M as Migration<S>>::Error, RevertReport>,
>;

mode!(async);

#[cfg(feature = "schema")]
crate::database::read::read!(async);
