//! Reading a cursor with a statement run beside it after its first row,
//! written once and emitted for both modes: what a driver read ahead, or
//! reads in full to free its connection, is lent once and in order.

use std::future::poll_fn;
use std::num::NonZeroUsize;

use rupa::core::ir::Statement;
use rupa::core::query::QueryResult;
use rupa::core::row::AsyncRowCursor;
use rupa::core::{Expect, RowCursor};
use rupa::prelude::*;

use super::{TWO, numbered, titles};
use crate::fixture::Note;

/// How many rows the results have: none, one that is also the last, and
/// more than a batch of two.
const COUNTS: [usize; 3] = [0, 1, 3];

fn notes() -> Query<Vec<Note>> {
    select::<Note>().order_by(Note::ID.asc()).all()
}

macro_rules! next_note {
    (sync, $cursor:ident) => {
        $cursor
            .next_row()
            .map(|row| Note::from_row(row.expect("a row")).expect("a note"))
    };
    (asynchronous, $cursor:ident) => {
        poll_fn(|cx| {
            $cursor
                .poll_next_row(cx)
                .map(|row| row.map(|row| Note::from_row(row.expect("a row")).expect("a note")))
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

macro_rules! beside_cases {
    ($mode:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use crate::rows::$mode::add;
            use rupa::$mode::{Portal, Transactional};

            /// Reads the notes `statement` selects through a cursor of `e`,
            /// running `beside` after the first, and returns them with its
            /// answer, if there was a first.
            pub(crate) $($async)* fn read_with_a_statement_beside<E, R>(
                e: &E,
                statement: Statement,
                batch: Option<NonZeroUsize>,
                beside: &Query<R>,
            ) -> (Vec<Note>, Option<R>)
            where
                E: Portal,
                R: QueryResult,
            {
                let mut cursor = e.cursor(statement, Expect::Many, batch).expect("opens");
                let mut read = Vec::new();
                let mut answer = None;

                while let Some(note) = next_note!($mode, cursor) {
                    if read.is_empty() {
                        let outcome = run_beside!($mode, cursor, beside)
                            .expect("the cursor runs statements")
                            .expect("it runs");

                        answer = Some(outcome.decode_for(beside).expect("decodes"));
                    }

                    read.push(note);
                }

                (read, answer)
            }

            /// Checks that the `count` notes are read in order, one at a
            /// time and in batches, and that the statement beside them
            /// answers for itself.
            $($async)* fn check<E: Portal>(e: &E, count: usize) {
                for batch in [None, Some(TWO)] {
                    let (read, answer) =
                        read_with_a_statement_beside(e, notes().into_statement(), batch, &notes())
                            $($await)*;

                    assert_eq!(answer.is_some(), count > 0);
                    assert_eq!(answer.unwrap_or_default(), read, "batches of {batch:?}");
                    assert_eq!(titles(read), numbered(count), "batches of {batch:?}");
                }
            }

            /// A result of no, one or several rows is read in full and in
            /// order around a statement run after its first row, in and out
            /// of a transaction.
            pub $($async)* fn rows_around_a_statement_beside_them<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                for count in COUNTS {
                    delete::<Note>()
                        .filter(Note::ID.gt(0))
                        .affected()
                        .execute(e)
                        $($await)*
                        .expect("no notes");
                    add(e, count)$($await)*;
                    check(e, count)$($await)*;

                    let tx = e.begin()$($await)*.expect("begin");

                    check(&tx, count)$($await)*;
                    tx.commit()$($await)*.expect("commit after the cursors are gone");
                }
            }
        }
    };
}

beside_cases!(sync, [], []);
beside_cases!(asynchronous, [async], [.await]);
