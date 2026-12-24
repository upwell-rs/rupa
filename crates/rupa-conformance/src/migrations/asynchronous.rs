//! The same cases against `rupa::migrate::asynchronous`, from the same source.

use std::convert::Infallible;
use std::future::Future;
use std::time::Duration;

use rupa::asynchronous::Blocking;
use rupa::asynchronous::Executor as Connection;
use rupa::migrate::Catalog;
use rupa::migrate::asynchronous::{
    Adopt, Apply, Inspect, Migration, Recover, Revert, Session, read_schema,
};
use rupa::migrate::commands::{self, Command, Outcome};

pub use super::Target;
use super::fixture::async_faulty::Faulty;
use super::{catalog, versions};

/// A migration target handing out independent dedicated async connections.
pub trait Harness: Target {
    /// The driver's async migration connection.
    type Session: Session + Send;

    /// Opens an independent connection to the target, with short lock waits.
    fn connect(&self) -> Self::Session;

    /// Opens a connection like [`connect`](Self::connect) whose migration
    /// runs wait at most `lock_wait` for locks other sessions hold and let
    /// each statement run at most `statement`, where the engine has such a
    /// limit; `None` when the harness does not cover session timeouts.
    fn bounded(&self, lock_wait: Duration, statement: Duration) -> Option<Self::Session> {
        let _ = (lock_wait, statement);

        None
    }

    /// Drives `future` to completion on the harness's executor.
    fn block_on<F: Future>(&self, future: F) -> F::Output;
}

/// A sync harness whose sessions run through `Blocking`, driven by pollster:
/// the async contracts on sync drivers, with no runtime.
pub struct Blocked<H>(pub H);

impl<H: super::sync::Harness> Target for Blocked<H> {
    fn reset(&mut self) {
        self.0.reset();
    }

    fn execute(&self, sql: &str) {
        self.0.execute(sql);
    }

    fn count(&self, sql: &str) -> i64 {
        self.0.count(sql)
    }

    fn table_exists(&self, name: &str) -> bool {
        self.0.table_exists(name)
    }

    fn forbidden_scripts(&self) -> &'static [&'static str] {
        self.0.forbidden_scripts()
    }

    fn outside_transaction_script(&self) -> &'static str {
        self.0.outside_transaction_script()
    }
}

impl<H: super::sync::Harness> Harness for Blocked<H> {
    type Session = Blocking<H::Session>;

    fn connect(&self) -> Blocking<H::Session> {
        Blocking(self.0.connect())
    }

    fn bounded(&self, lock_wait: Duration, statement: Duration) -> Option<Blocking<H::Session>> {
        self.0.bounded(lock_wait, statement).map(Blocking)
    }

    fn block_on<F: Future>(&self, future: F) -> F::Output {
        pollster::block_on(future)
    }
}

/// An async call is awaited on the harness's executor.
macro_rules! wait {
    ($h:expr, $call:expr) => {
        $h.block_on($call)
    };
}

#[macro_use]
/// Helpers shared by the migration conformance cases.
mod support {
    include!("cases/support.rs");
}
mod adoption {
    include!("cases/adoption.rs");
}
mod bounded {
    include!("cases/bounded.rs");
}
/// JSON columns, their indexes, and operator-class indexes in planned tables.
mod classes {
    include!("cases/classes.rs");
}
mod commands_cases {
    include!("cases/commands.rs");
}
/// Preflight refusals of comments the engine would cut or change.
mod comment_limits {
    include!("cases/comment_limits.rs");
}
mod comments {
    include!("cases/comments.rs");
}
mod constraints {
    include!("cases/constraints.rs");
}
mod control {
    include!("cases/control.rs");
}
mod decimal {
    include!("cases/decimal.rs");
}
/// How the columns of an enum change without enum types, or refuse to.
mod enum_columns {
    include!("cases/enum_columns.rs");
}
/// Which columns an enum change reaches, whatever made them.
mod enum_reach {
    include!("cases/enum_reach.rs");
}
mod enums {
    include!("cases/enums.rs");
}
mod exclusion {
    include!("cases/exclusion.rs");
}
mod expressions {
    include!("cases/expressions.rs");
}
mod fold {
    include!("cases/fold.rs");
}
mod history {
    include!("cases/history.rs");
}
mod inspection {
    include!("cases/inspection.rs");
}
mod keys {
    include!("cases/keys.rs");
}
mod kinds {
    include!("cases/kinds.rs");
}
mod members {
    include!("cases/members.rs");
}
mod nontransactional {
    include!("cases/nontransactional.rs");
}
/// Columns that default to the current date and time.
mod now_default {
    include!("cases/now_default.rs");
}
/// The raw current time as a default.
mod raw_now {
    include!("cases/raw_now.rs");
}
mod ordering {
    include!("cases/ordering.rs");
}
/// Every point a migration in parts can fail at.
mod part_faults {
    include!("cases/part_faults.rs");
}
/// Migrations that commit between their operations.
mod parts {
    include!("cases/parts.rs");
}
/// PostgreSQL operators planted on the search path, which rupa must never call.
mod planted {
    include!("cases/planted.rs");
}
mod portable_enums {
    include!("cases/portable_enums.rs");
}
/// Reading the schema of a live database, and what a read leaves out.
mod read_schema {
    include!("cases/read_schema.rs");
}
mod recovery {
    include!("cases/recovery.rs");
}
mod renames {
    include!("cases/renames.rs");
}
mod reversal {
    include!("cases/reversal.rs");
}
mod schema {
    include!("cases/schema.rs");
}
mod snapshots {
    include!("cases/snapshots.rs");
}
mod timeouts {
    include!("cases/timeouts.rs");
}
mod types {
    include!("cases/types.rs");
}

/// Runs `command` through the operator commands on a connection to `h`,
/// opened first: a harness may block on its own executor to connect.
fn operate<'c, H: Harness, M: Migration<H::Session> + Send + Sync>(
    h: &H,
    catalog: &'c Catalog<'_, M>,
    command: &Command<'_>,
) -> Outcome<'c> {
    let session = h.connect();

    h.block_on(commands::asynchronous::run(catalog, command, || {
        std::future::ready(Ok::<_, Infallible>(session))
    }))
}

/// Runs `command` through the operator commands against a target that
/// refuses connections.
fn unreachable<'c, H: Harness, M: Migration<H::Session> + Send + Sync>(
    catalog: &'c Catalog<'_, M>,
    command: &Command<'_>,
) -> Outcome<'c> {
    pollster::block_on(commands::asynchronous::run(catalog, command, || async {
        Err::<H::Session, _>(std::io::Error::other("connection refused"))
    }))
}

/// Runs every case through the async contracts.
pub fn run<H: Harness + Sync>(h: &mut H) {
    all_cases!("async", h);
}
