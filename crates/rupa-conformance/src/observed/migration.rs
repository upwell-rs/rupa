//! What migration runs report: the run, each migration and each step in it,
//! with no name, script or value of theirs, and nothing of the statements the
//! runner sends on its own account.

use std::future::{pending, poll_fn};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use rupa::core::ir::TableRef;
use rupa::migrate::schema::{SchemaOp, Table};
use rupa::migrate::{
    Catalog, Error, Metadata, MigrationInfo, Policy, Recovery, RecoveryAction, Reversal,
    RevertTarget, RunError, VersionScheme,
};
use rupa::{Dialect, DialectId, Execute as _, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::work::Work;
use super::{NOTHING, captured_async, captured_sync};
use crate::migrations::fixture::planned_with;

const STREAM: &str = "observed-stream";
/// The name of the table migration `1` creates.
const TABLE: &str = "observed_table";
/// A value in its script.
const VALUE: &str = "observed-value";
/// The name of a table that does not exist.
const ABSENT: &str = "observed_absent";
/// Everything above that may not be reported.
const SECRETS: [&str; 4] = [TABLE, VALUE, ABSENT, "INSERT INTO"];

/// The columns of the table migration `1` creates.
#[derive(Debug, rupa::Entity)]
#[entity(table = "observed_table")]
struct Row {
    #[id]
    id: i64,
    title: String,
}

/// What a Rust migration does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// Creates a table, writes to it with a script and runs a typed statement;
    /// undone by dropping the table.
    Works,
    /// Runs a script the database refuses.
    Fails,
    /// Runs a script that is refused before it is sent.
    Refused,
    /// Never ends.
    Hangs,
}

/// A Rust migration.
struct Rust {
    metadata: &'static Metadata,
    body: Body,
}

impl Rust {
    fn new(version: &'static str, policy: Policy, body: Body) -> Self {
        Self {
            metadata: planned_with(version, policy),
            body,
        }
    }
}

impl MigrationInfo for Rust {
    fn info(&self) -> &'static Metadata {
        self.metadata
    }

    fn reversal(&self) -> Reversal {
        match self.body {
            Body::Works => Reversal::Imperative,
            Body::Fails | Body::Refused | Body::Hangs => Reversal::Irreversible,
        }
    }
}

fn catalog(entries: &[Rust]) -> Catalog<'_, Rust> {
    Catalog::new(STREAM, VersionScheme::Numbered, entries).expect("a valid catalog")
}

/// Checks that `reported` holds exactly the work of `expected`: what it did,
/// how it ended and what it was part of.
fn assert_work(reported: &Reported, expected: &[(&str, &str, Option<&str>)]) {
    let seen: Vec<_> = reported
        .work
        .iter()
        .map(|work| {
            (
                work.what.as_str(),
                work.outcome.as_str(),
                work.within.as_deref(),
            )
        })
        .collect();

    assert_eq!(seen, expected, "{reported:?}");
}

/// Checks that the statements of `reported` are `raw` ones without a text, in
/// a migration, this many.
fn assert_steps(reported: &Reported, count: usize) {
    assert_eq!(reported.operations(), vec!["raw"; count]);

    for statement in &reported.statements {
        assert_eq!(statement.within, Some("migration"));
        assert_eq!(statement.sql, None);
    }
}

/// The work a run did on [`STREAM`].
fn on_stream(reported: &Reported) -> impl Iterator<Item = &Work> {
    reported
        .work
        .iter()
        .filter(|work| work.stream.as_deref() == Some(STREAM))
}

/// Set by a migration that hangs, once it does.
static HANGS: AtomicBool = AtomicBool::new(false);

/// What a migration that never ends does. Only an async run can be cancelled.
macro_rules! hang {
    (sync) => {
        unreachable!("no sync run is cancelled")
    };
    (asynchronous) => {{
        HANGS.store(true, Ordering::Relaxed);
        pending::<()>().await
    }};
}

macro_rules! migration_cases {
    (
        $(#[$doc:meta])* $name:ident, $mode:ident, $connect:path, $captured:ident,
        [$($async:tt)*], [$($await:tt)*]
    ) => {
        /// The Rust migrations of one mode, and the cases that run them.
        mod $mode {
            use super::*;
            use rupa::migrate::$mode::{Context, Inspect as _, Migration, Recover as _, Session};
            use rupa_migrate::$mode::read_schema;

            impl<S: Session> Migration<S> for Rust {
                type Error = Error<S::Error>;

                $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                    match self.body {
                        Body::Works => {
                            context
                                .schema(&SchemaOp::CreateTable(Table::of::<Row>()))
                                $($await)*?;
                            context
                                .script(&format!("INSERT INTO {TABLE} (id, title) VALUES (1, '{VALUE}');"))
                                $($await)*?;
                            raw()
                                .sql(NOTHING)
                                .rows::<Vec<i64>>()
                                .execute(context)
                                $($await)*?;
                        }
                        Body::Fails => {
                            context
                                .script(&format!("INSERT INTO {ABSENT} VALUES ('{VALUE}');"))
                                $($await)*?;
                        }
                        Body::Refused => {
                            context.script(&format!("SELECT '{VALUE}"))$($await)*?;
                        }
                        Body::Hangs => hang!($mode),
                    }

                    Ok(())
                }

                $($async)* fn down(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                    context
                        .schema(&SchemaOp::DropTable(TableRef::new(TABLE)))
                        $($await)*
                }
            }

            /// Applies, inspects and undoes a migration of each kind of step.
            pub $($async)* fn applied_and_undone<S: Session>(session: &mut S, policy: Policy) {
                let capture = Capture::new(Level::TRACE);
                let dialect = session.dialect().id();
                let entries = [Rust::new("1", policy, Body::Works)];
                let catalog = catalog(&entries);

                $captured!(capture, {
                    session.apply(&catalog)$($await)*.expect("applies");
                    session
                        .revert(&catalog, RevertTarget::Last(1))
                        $($await)*
                        .expect("reverts");
                });

                let reported = Reported::of(&capture)
                    .on(dialect)
                    .succeeded()
                    .hiding(&SECRETS);

                assert_steps(&reported, 2);
                assert_eq!(on_stream(&reported).count(), 4);
                assert_work(
                    &reported,
                    &[
                        ("run apply", "succeeded", None),
                        ("apply 1", "succeeded", Some("run apply")),
                        ("create_table", "succeeded", Some("apply 1")),
                        ("run revert", "succeeded", None),
                        ("undo 1", "succeeded", Some("run revert")),
                        ("drop_table", "succeeded", Some("undo 1")),
                    ],
                );
            }

            /// Reads the journal, which reports the run only, and the schema,
            /// whose queries go through the session like any statement.
            pub $($async)* fn inspected<S: Session>(mut session: S, policy: Policy) {
                let capture = Capture::new(Level::TRACE);
                let entries = [Rust::new("1", policy, Body::Works)];
                let catalog = catalog(&entries);

                $captured!(capture, {
                    read_schema(&mut session)$($await)*.expect("reads the schema");
                });

                let read = Reported::of(&capture).succeeded();
                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    catalog.status(session)$($await)*.expect("reads the journal");
                });

                let reported = Reported::of(&capture);

                assert_work(&read, &[("run read_schema", "succeeded", None)]);
                assert!(
                    read.statements
                        .iter()
                        .all(|statement| statement.within == Some("migration_run"))
                );
                assert_work(&reported, &[("run inspect", "succeeded", None)]);
                assert_eq!(reported.operations(), [""; 0]);
            }

            /// Applies a migration that fails as `body` does, having sent this
            /// many `scripts`, then records that its effects are undone where
            /// they are uncertain.
            pub $($async)* fn failed<S: Session>(
                mut session: S,
                other: S,
                policy: Policy,
                (body, scripts): (Body, usize),
            ) {
                let capture = Capture::new(Level::TRACE);
                let entries = [Rust::new("2", policy, body)];
                let catalog = catalog(&entries);

                let error = $captured!(capture, {
                    session.apply(&catalog)$($await)*.expect_err("the script fails")
                });
                let reported = Reported::of(&capture).failed().hiding(&SECRETS);

                assert_steps(&reported, scripts);
                assert_work(
                    &reported,
                    &[
                        ("run apply", "failed", None),
                        ("apply 2", "failed", Some("run apply")),
                    ],
                );

                for work in &reported.work {
                    assert!(work.error.is_some());
                    assert!(reported.statements.iter().all(|sent| sent.error == work.error));
                }

                if let RunError::Migration { cleanup, .. } = &error
                    && let [Error::Uncertain(attempt)] = cleanup[..]
                {
                    let undone = Recovery::new(RecoveryAction::Restored(attempt), "a test");
                    let capture = Capture::new(Level::TRACE);

                    $captured!(capture, {
                        catalog.recover(other, &undone)$($await)*.expect("recovers");
                    });

                    let reported = Reported::of(&capture);

                    assert_work(&reported, &[("run recover", "succeeded", None)]);
                    assert_eq!(reported.operations(), [""; 0]);
                }
            }
        }

        $(#[$doc])*
        pub $($async)* fn $name<S>(connect: impl $connect)
        where
            S: rupa::migrate::$mode::Session,
        {
            let mut session = connect()$($await)*;
            let policy = policy(session.dialect().id());

            $mode::applied_and_undone(&mut session, policy)$($await)*;

            for failure in [(Body::Refused, 0), (Body::Fails, 1)] {
                $mode::failed(connect()$($await)*, connect()$($await)*, policy, failure)
                    $($await)*;
            }

            $mode::inspected(connect()$($await)*, policy)$($await)*;
        }
    };
}

/// The policy a Rust migration runs under on `dialect`.
fn policy(dialect: DialectId) -> Policy {
    match dialect {
        DialectId::MySql => Policy::NonTransactional,
        _ => Policy::TransactionalRequired,
    }
}

migration_cases!(
    /// Checks what runs of Rust migrations report on the connections `connect`
    /// opens to an empty database.
    run_observed_migration,
    asynchronous,
    AsyncFn() -> S,
    captured_async,
    [async],
    [.await]
);
migration_cases!(
    /// [`run_observed_migration`] on sync sessions.
    run_observed_migration_sync,
    sync,
    Fn() -> S,
    captured_sync,
    [],
    []
);

/// Checks that a run cancelled inside a migration ends the spans of both and
/// reports them as cancelled. `session` is unusable afterwards, and its
/// database may hold an unresolved attempt.
pub async fn run_observed_cancelled_migration<S>(mut session: S)
where
    S: rupa::migrate::asynchronous::Session,
{
    let capture = Capture::new(Level::TRACE);
    let entries = [Rust::new("3", policy(session.dialect().id()), Body::Hangs)];
    let catalog = catalog(&entries);

    captured_async!(capture, {
        let mut run = pin!(session.apply(&catalog));

        poll_fn(|cx| {
            assert!(run.as_mut().poll(cx).is_pending(), "the migration hangs");

            match HANGS.swap(false, Ordering::Relaxed) {
                true => Poll::Ready(()),
                false => Poll::Pending,
            }
        })
        .await;
    });

    assert_work(
        &Reported::of(&capture),
        &[
            ("run apply", "cancelled", None),
            ("apply 3", "cancelled", Some("run apply")),
        ],
    );
}
