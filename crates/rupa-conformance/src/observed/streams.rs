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

/// The title of the notes these cases read.
const STREAMED: &str = "observed-streamed";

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
            use rupa::$mode::{Portal, Transaction, Transactional};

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
                let beside = raw().sql(NOTHING).rows::<Vec<i64>>();

                let rows = $captured!(capture, {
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
                    .with_text_naming("notes");

                assert_eq!(batches.len(), 2);
                assert_eq!(reported.operations(), ["select"]);
            }
        }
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
