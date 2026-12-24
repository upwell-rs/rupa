//! The cases against `rupa::migrate::sync`.

use std::convert::Infallible;
use std::time::Duration;

use rupa::migrate::Catalog;
use rupa::migrate::commands::{self, Command, Outcome};
use rupa::migrate::sync::{
    Adopt, Apply, Inspect, Migration, Recover, Revert, Session, read_schema,
};
use rupa::sync::Executor as Connection;

pub use super::Target;
use super::fixture::sync_faulty::Faulty;
use super::{catalog, versions};

/// A migration target handing out independent dedicated sync connections.
pub trait Harness: Target {
    /// The driver's native migration connection.
    type Session: Session + Send + Sync;

    /// Opens an independent connection to the target. Lock waits should be
    /// short, since exclusion cases expect a busy competitor to give up.
    fn connect(&self) -> Self::Session;

    /// Opens a connection like [`connect`](Self::connect) whose migration
    /// runs wait at most `lock_wait` for locks other sessions hold and let
    /// each statement run at most `statement`, where the engine has such a
    /// limit; `None` when the harness does not cover session timeouts.
    fn bounded(&self, lock_wait: Duration, statement: Duration) -> Option<Self::Session> {
        let _ = (lock_wait, statement);

        None
    }
}

/// A sync call is its own result.
macro_rules! wait {
    ($h:expr, $call:expr) => {
        $call
    };
}

#[macro_use]
/// Helpers shared by the migration conformance cases.
#[path = "cases/support.rs"]
mod support;
#[path = "cases/adoption.rs"]
mod adoption;
#[path = "cases/bounded.rs"]
mod bounded;
/// JSON columns, their indexes, and operator-class indexes in planned tables.
#[path = "cases/classes.rs"]
mod classes;
#[path = "cases/commands.rs"]
mod commands_cases;
/// Preflight refusals of comments the engine would cut or change.
#[path = "cases/comment_limits.rs"]
mod comment_limits;
#[path = "cases/comments.rs"]
mod comments;
#[path = "cases/constraints.rs"]
mod constraints;
#[path = "cases/control.rs"]
mod control;
#[path = "cases/decimal.rs"]
mod decimal;
/// How the columns of an enum change without enum types, or refuse to.
#[path = "cases/enum_columns.rs"]
mod enum_columns;
/// Which columns an enum change reaches, whatever made them.
#[path = "cases/enum_reach.rs"]
mod enum_reach;
#[path = "cases/enums.rs"]
mod enums;
#[path = "cases/exclusion.rs"]
mod exclusion;
#[path = "cases/expressions.rs"]
mod expressions;
/// Plans folded into a schema, and the catalog check built on them.
#[path = "cases/fold.rs"]
mod fold;
#[path = "cases/history.rs"]
mod history;
#[path = "cases/inspection.rs"]
mod inspection;
#[path = "cases/keys.rs"]
mod keys;
#[path = "cases/kinds.rs"]
mod kinds;
#[path = "cases/members.rs"]
mod members;
#[path = "cases/nontransactional.rs"]
mod nontransactional;
/// Columns that default to the current date and time.
#[path = "cases/now_default.rs"]
mod now_default;
#[path = "cases/ordering.rs"]
mod ordering;
/// Every point a migration in parts can fail at.
#[path = "cases/part_faults.rs"]
mod part_faults;
/// Migrations that commit between their operations.
#[path = "cases/parts.rs"]
mod parts;
/// PostgreSQL operators planted on the search path, which rupa must never call.
#[path = "cases/planted.rs"]
mod planted;
#[path = "cases/portable_enums.rs"]
mod portable_enums;
/// The raw current time as a default.
#[path = "cases/raw_now.rs"]
mod raw_now;
/// Reading the schema of a live database, and what a read leaves out.
#[path = "cases/read_schema.rs"]
mod read_schema;
#[path = "cases/recovery.rs"]
mod recovery;
#[path = "cases/renames.rs"]
mod renames;
#[path = "cases/reversal.rs"]
mod reversal;
#[path = "cases/schema.rs"]
mod schema;
#[path = "cases/snapshots.rs"]
mod snapshots;
#[path = "cases/timeouts.rs"]
mod timeouts;
/// Steps that create, change, rename and drop types.
#[path = "cases/types.rs"]
mod types;

/// Runs `command` through the operator commands, connecting to `h`.
fn operate<'c, H: Harness, M: Migration<H::Session>>(
    h: &H,
    catalog: &'c Catalog<'_, M>,
    command: &Command<'_>,
) -> Outcome<'c> {
    commands::sync::run(catalog, command, || Ok::<_, Infallible>(h.connect()))
}

/// Runs `command` through the operator commands against a target that
/// refuses connections.
fn unreachable<'c, H: Harness, M: Migration<H::Session>>(
    catalog: &'c Catalog<'_, M>,
    command: &Command<'_>,
) -> Outcome<'c> {
    commands::sync::run(catalog, command, || {
        Err::<H::Session, _>(std::io::Error::other("connection refused"))
    })
}

/// Runs every case through the sync contracts.
pub fn run<H: Harness + Sync>(h: &mut H) {
    all_cases!("sync", h);
}
