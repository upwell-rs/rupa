//! The cases of cursors and transactions: what they fetch, begin and end is
//! no statement. Written once and emitted for both modes.

use std::future::poll_fn;

use rupa::core::row::AsyncRowCursor;
use rupa::core::{Expect, RowCursor};
use rupa::prelude::*;
use rupa::{Dialect, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{NOTHING, captured_async, captured_sync, note};
use crate::fixture::Note;
use crate::rows::TWO;
use crate::rows::loaded::items_in_twos;

/// The title of the notes these cases read.
const STREAMED: &str = "observed-streamed";

/// The number of `#[loaded]` fields of the items a snapshot reads.
const LOADED: usize = 3;

fn streamed_notes() -> <Note as Model>::Select {
    select::<Note>()
        .filter(Note::TITLE.eq(STREAMED))
        .order_by(Note::ID.asc())
}

macro_rules! stream_cases {
    ($mode:ident, $read:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use crate::rows::$read::collect;
            use crate::rows::loaded::$mode::seed;
            use rupa::$mode::{BoxTx, Portal, Transaction, Transactional};

            /// Reads the streamed notes through a cursor of `e`, running a
            /// statement beside the first, and counts them.
            $($async)* fn read_with_a_statement_beside<E: Portal>(e: &E) -> usize {
                let beside = raw().sql(NOTHING).rows::<Vec<i64>>();
                let mut cursor = e
                    .cursor(streamed_notes().all().into_statement(), Expect::Many, None)
                    .expect("opens");
                let mut rows = 0;

                while next_row!($mode, cursor).is_some() {
                    if rows == 0 {
                        run_beside!($mode, cursor, beside)
                            .expect("the cursor runs statements")
                            .expect("it runs");
                    }

                    rows += 1;
                }

                rows
            }

            /// A streamed query is one observation however many rows it
            /// yields.
            pub $($async)* fn a_streamed_query<E: Portal>(e: &E) {
                let capture = Capture::new(Level::TRACE);

                for _ in 0..3 {
                    insert::<Note>()
                        .value(&note(STREAMED))
                        .affected()
                        .execute(e)
                        $($await)*
                        .expect("insert");
                }

                let rows = $captured!(capture, {
                    collect(streamed_notes().streamed().execute(&e))$($await)*
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .with_text_naming("notes")
                    .hiding(&[STREAMED]);

                assert_eq!(rows.len(), 3);
                assert_eq!(reported.operations(), ["select"]);
            }

            /// A statement run beside an open cursor is observed on its
            /// own, and the cursor's rows are not observed.
            pub $($async)* fn a_statement_beside_a_cursor<E: Portal>(e: &E) {
                let capture = Capture::new(Level::TRACE);

                let rows = $captured!(capture, {
                    read_with_a_statement_beside(e)$($await)*
                });
                let reported = Reported::of(&capture).on(e.dialect().id()).succeeded();

                assert_eq!(rows, 3);
                assert_eq!(reported.operations(), ["select", "raw"]);
                assert_eq!(reported.statements[1].sql.as_deref(), Some(NOTHING));
            }

            /// Inside a transaction a statement is a child of its span, and
            /// beginning, committing and rolling back are no statements.
            pub $($async)* fn statements_in_a_transaction<E>(e: &E)
            where
                E: Transactional,
            {
                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    let tx = e.begin()$($await)*.expect("begin");

                    streamed_notes().all().execute(&tx)$($await)*.expect("select");

                    let savepoint = tx.begin()$($await)*.expect("savepoint");

                    savepoint.commit()$($await)*.expect("release");
                    tx.commit()$($await)*.expect("commit");

                    let discarded = e.begin()$($await)*.expect("begin");

                    discarded.rollback()$($await)*.expect("rollback");
                });

                let reported = Reported::of(&capture).on(e.dialect().id()).succeeded();

                assert_eq!(reported.operations(), ["select"]);
                assert_eq!(reported.statements[0].within, Some("transaction"));
                assert_eq!(
                    reported.transactions,
                    ["committed", "committed", "rolled_back"]
                );
            }

            /// Rows streamed in a transaction, and a statement beside them,
            /// are children of its span.
            pub $($async)* fn rows_in_a_transaction<'e, E>(e: &'e E)
            where
                E: Transactional,
                E::Tx<'e>: Portal,
            {
                let capture = Capture::new(Level::TRACE);

                let rows = $captured!(capture, {
                    let tx = e.begin()$($await)*.expect("begin");
                    let streamed =
                        collect(streamed_notes().streamed().execute(&tx))$($await)*.len();
                    let read = read_with_a_statement_beside(&tx)$($await)*;

                    tx.commit()$($await)*.expect("commit");

                    (streamed, read)
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .in_a_transaction();

                assert_eq!(rows, (3, 3));
                assert_eq!(reported.operations(), ["select", "select", "raw"]);
                assert_eq!(reported.transactions, ["committed"]);
            }

            /// Batches in a transaction, which PostgreSQL fetches through a
            /// server-side cursor, are one observation: no fetch is one.
            pub $($async)* fn batches_in_a_transaction<'e, E>(e: &'e E)
            where
                E: Transactional,
                E::Tx<'e>: Portal,
            {
                let capture = Capture::new(Level::TRACE);

                let batches = $captured!(capture, {
                    let tx = e.begin()$($await)*.expect("begin");
                    let batches =
                        collect(streamed_notes().batches(TWO).execute(&tx))$($await)*;

                    tx.commit()$($await)*.expect("commit");

                    batches
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .in_a_transaction()
                    .with_text_naming("notes");

                assert_eq!(batches.len(), 2);
                assert_eq!(reported.operations(), ["select"]);
            }

            /// A type-erased transaction streams inside its span too.
            pub $($async)* fn a_stream_through_an_erased_transaction<E>(e: &E)
            where
                E: Transactional,
            {
                let capture = Capture::new(Level::TRACE);

                let read = $captured!(capture, {
                    let tx = BoxTx::new(e.begin()$($await)*.expect("begin"));
                    let rows = collect(streamed_notes().streamed().execute(&tx))$($await)*;
                    let batches =
                        collect(streamed_notes().batches(TWO).execute(&tx))$($await)*;

                    tx.commit()$($await)*.expect("commit");

                    (rows.len(), batches.len())
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .in_a_transaction();

                assert_eq!(read, (3, 2));
                assert_eq!(reported.operations(), ["select", "select"]);
                assert_eq!(reported.transactions, ["committed"]);
            }

            /// Outside a transaction, a stream that loads `#[loaded]` fields
            /// opens a snapshot: one transaction, which its own statement
            /// and the loads of both batches belong to.
            pub $($async)* fn a_stream_that_opens_a_snapshot<E: Portal>(e: &E) {
                let capture = Capture::new(Level::TRACE);

                seed(e)$($await)*;

                let batches = $captured!(capture, {
                    collect(items_in_twos().execute(&e))$($await)*
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .in_a_transaction();

                assert_eq!(batches.len(), 2);
                assert!(batches.iter().all(Result::is_ok));
                assert_eq!(reported.operations(), ["select"; 1 + 2 * LOADED]);
                assert_eq!(reported.transactions, [snapshot_end!($mode)]);
            }
        }
    };
}

/// How the transaction of a stream's snapshot ends: a sync cursor drops it,
/// which rolls it back, and an async one commits it after its last row.
macro_rules! snapshot_end {
    (sync) => {
        "dropped"
    };
    (asynchronous) => {
        "committed"
    };
}

macro_rules! next_row {
    (sync, $cursor:ident) => {
        $cursor.next_row().map(|row| row.map(drop).expect("a row"))
    };
    (asynchronous, $cursor:ident) => {
        poll_fn(|cx| {
            $cursor
                .poll_next_row(cx)
                .map(|row| row.map(|row| row.map(drop).expect("a row")))
        })
        .await
    };
}

macro_rules! run_beside {
    (sync, $cursor:ident, $query:ident) => {
        $cursor.run_beside($query.statement(), $query.expect())
    };
    (asynchronous, $cursor:ident, $query:ident) => {
        poll_fn(|cx| $cursor.poll_beside(cx, $query.statement(), $query.expect())).await
    };
}

stream_cases!(sync, iterate, captured_sync, [], []);
stream_cases!(asynchronous, poll, captured_async, [async], [.await]);
