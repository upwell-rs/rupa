//! What a run reports about itself: the work it does, and `observed!`, which
//! does it.

use rupa_core::dialect::DialectId;
use rupa_core::observe::{
    MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, SchemaChange, Slow, Work,
};
use rupa_core::schema::SchemaOp;

use crate::{CatalogEntry, Direction};

/// Does `$call`, which is what `$work` describes, and reports it: the same
/// call in both modes, awaited if the first argument is `[.await]`.
macro_rules! observed {
    ([] $work:expr, $call:expr) => {
        $work.now(|| $call)
    };
    ([.await] $work:expr, $call:expr) => {
        $work.awaited($call).await
    };
}

/// Runs `$call`, which carries out `$command` on `$session`, and reports it as
/// a run on migrations of `$stream`. The first argument is `observed!`'s.
macro_rules! observed_run {
    ([$($await:tt)*] $command:ident, $session:ident, $stream:expr, $call:expr) => {{
        let dialect = rupa_core::dialect::Dialect::id($session.dialect());
        let command = rupa_core::observe::MigrationCommand::$command;
        let work = $crate::runner::run(dialect, $stream, command);

        $crate::runner::observed!([$($await)*] work, $call)
    }};
}

pub(crate) use {observed, observed_run};

/// A run of `command` on migrations of `stream`.
pub(crate) const fn run(
    dialect: DialectId,
    stream: Option<&str>,
    command: MigrationCommand,
) -> Work<'_> {
    Work::MigrationRun(MigrationRun::new(dialect, stream, command))
}

/// Running `entry` of `stream` in `direction`.
pub(crate) const fn migration<'a>(
    dialect: DialectId,
    stream: &'a str,
    entry: &CatalogEntry,
    direction: Direction,
) -> Work<'a> {
    let direction = match direction {
        Direction::Up => MigrationDirection::Apply,
        Direction::Down { .. } => MigrationDirection::Undo,
    };

    Work::Migration(MigrationInfo::new(
        dialect,
        stream,
        entry.version.reported(),
        direction,
    ))
}

/// A script of hand-written SQL. It never counts as slow: a pool's threshold
/// is about the application's statements.
pub(crate) fn script(dialect: DialectId) -> Work<'static> {
    Work::script(dialect, Slow::default())
}

/// The schema operation `op`.
pub(crate) const fn schema_change(op: &SchemaOp, dialect: DialectId) -> Work<'static> {
    Work::SchemaChange(SchemaChange::of(dialect, op))
}
