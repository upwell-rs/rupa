//! The cases of streams whose rows the database fails to compute, before or
//! after the first ones, written once and emitted for both modes.

use rupa::prelude::*;
use rupa::{Dialect, DialectId, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{captured_async, captured_sync};
use crate::rows::TWO;

/// A view whose rows the database fails to compute.
#[derive(Debug, Entity)]
#[entity(table = "failing", schema = "conformance")]
struct Failing {
    #[id]
    n: i64,
}

/// Creates the view [`Failing`] reads, over the notes. Planning a query of it
/// succeeds; computing its first row fails: a division by zero, a subquery
/// that returns several rows, and the absolute value of an integer that has
/// none.
fn create_failing(dialect: DialectId) -> Query<u64> {
    let view = match dialect {
        DialectId::Postgres => {
            "CREATE VIEW conformance.failing AS \
             SELECT 1 / (id - id) AS n FROM conformance.notes"
        }
        DialectId::MySql => {
            "CREATE VIEW conformance.failing AS \
             SELECT (SELECT other.id FROM conformance.notes AS other WHERE other.id <> note.id) \
             AS n FROM conformance.notes AS note"
        }
        _ => {
            "CREATE VIEW conformance.failing AS \
             SELECT abs(-9223372036854775807 - (id > 0)) AS n FROM conformance.notes"
        }
    };

    raw().sql(view).affected()
}

/// Creates the view [`Failing`] reads, over no table: its first two rows are
/// computed, and its third one fails as [`create_failing`]'s first does.
fn create_failing_later(dialect: DialectId) -> Query<u64> {
    let view = match dialect {
        DialectId::Postgres => {
            "CREATE VIEW conformance.failing AS \
             SELECT 1 / (3 - step) AS n FROM generate_series(1, 4) AS step"
        }
        DialectId::MySql => {
            "CREATE VIEW conformance.failing AS \
             SELECT step.n + 9223372036854775805 AS n \
             FROM (SELECT 1 AS n UNION ALL SELECT 2 UNION ALL SELECT 3) AS step"
        }
        _ => {
            "CREATE VIEW conformance.failing AS \
             SELECT abs(-9223372036854775807 - (step.n > 2)) AS n \
             FROM (SELECT 1 AS n UNION ALL SELECT 2 UNION ALL SELECT 3) AS step"
        }
    };

    raw().sql(view).affected()
}

/// What a stream of rows and one of batches yielded.
type Read<E> = (Vec<Result<Failing, E>>, Vec<Result<Vec<Failing>, E>>);

macro_rules! failing_stream_cases {
    ($mode:ident, $read:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use crate::rows::$read::collect;
            use rupa::$mode::{Portal, Transaction, Transactional};

            /// Creates the view [`Failing`] reads with `view`, reads it one
            /// row at a time, and in batches in a transaction, which
            /// PostgreSQL fetches through a server-side cursor, and drops it.
            /// `capture` sees the reads only.
            $($async)* fn read_failing<'e, E>(
                e: &'e E,
                view: Query<u64>,
                capture: &Capture,
            ) -> Read<E::Error>
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                view.execute(e)$($await)*.expect("create the view");

                let read = $captured!(capture, {
                    let rows = collect(select::<Failing>().streamed().execute(&e))$($await)*;
                    let tx = e.begin()$($await)*.expect("begin");
                    let batches =
                        collect(select::<Failing>().batches(TWO).execute(&tx))$($await)*;

                    tx.rollback()$($await)*.expect("rollback");

                    (rows, batches)
                });

                raw()
                    .sql("DROP VIEW conformance.failing")
                    .affected()
                    .execute(e)
                    $($await)*
                    .expect("drop the view");

                read
            }

            /// A query the database plans but fails to run is reported as
            /// failed, once, and its stream yields the error, once.
            pub $($async)* fn a_stream_that_fails_while_it_runs<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                let capture = Capture::new(Level::TRACE);
                let view = create_failing(e.dialect().id());
                let (rows, batches) = read_failing(e, view, &capture)$($await)*;
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .failed()
                    .with_text_naming("failing");

                assert!(matches!(rows[..], [Err(_)]), "{rows:?}");
                assert!(matches!(batches[..], [Err(_)]), "{batches:?}");
                assert_eq!(reported.operations(), ["select", "select"]);
                assert_eq!(reported.statements[1].within, Some("transaction"));
                assert_eq!(reported.transactions, ["rolled_back"]);
                assert_eq!(reported.failed_fetches, []);
            }

            /// Rows that fail once the statement was reported as succeeded
            /// are reported by one more event, inside the transaction if
            /// there is one.
            pub $($async)* fn a_stream_that_fails_after_its_first_rows<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                let capture = Capture::new(Level::TRACE);
                let view = create_failing_later(e.dialect().id());
                let (rows, batches) = read_failing(e, view, &capture)$($await)*;
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .with_text_naming("failing");
                let within: Vec<_> = reported
                    .failed_fetches
                    .iter()
                    .map(|failure| (failure.what.as_deref(), failure.within))
                    .collect();

                assert!(matches!(rows[..], [Ok(_), Ok(_), Err(_)]), "{rows:?}");
                assert!(matches!(batches[..], [Ok(_), Err(_)]), "{batches:?}");
                assert_eq!(reported.operations(), ["select", "select"]);
                assert_eq!(
                    within,
                    [(Some("select"), None), (Some("select"), Some("transaction"))]
                );
                assert_eq!(reported.transactions, ["rolled_back"]);
            }
        }
    };
}

failing_stream_cases!(sync, iterate, captured_sync, [], []);
failing_stream_cases!(asynchronous, poll, captured_async, [async], [.await]);
