//! The streamed-result cases (`rows_*`), written once and emitted for both
//! modes by `rows_cases!`: `sync` runs them on a [`SyncHarness`], since
//! `Blocking` does not stream, and `asynchronous` on a [`Harness`]. The
//! ones that need no transaction run on pools too
//! ([`run_pool_rows`](crate::run_pool_rows)), and most run on one shared
//! connection ([`run_single_rows`](crate::run_single_rows)), with the
//! [`single`] case. [`opened`] holds the cases for repository streams
//! opened before they are read: by awaiting them, or, in a sync
//! repository, by calling them; [`loaded`] the cases for a model with
//! `#[loaded]` fields, whose stream loads each batch before yielding it.
//!
//! [`SyncHarness`]: crate::SyncHarness
//! [`Harness`]: crate::Harness

use std::fmt::Debug;
use std::num::NonZeroUsize;

use rupa::Batch;
use rupa::fetch::Stream;
use rupa::prelude::*;

use crate::fixture::{NewNote, Note};

pub mod loaded;
pub mod opened;
pub mod run_time_text;

pub(crate) const TWO: NonZeroUsize = NonZeroUsize::new(2).expect("two is not zero");

fn note(title: String) -> NewNote {
    NewNote {
        title,
        pinned: false,
    }
}

fn titles(notes: impl IntoIterator<Item = Note>) -> Vec<String> {
    notes.into_iter().map(|n| n.title).collect()
}

fn numbered(count: usize) -> Vec<String> {
    (1..=count).map(|n| format!("n{n}")).collect()
}

/// Every note, oldest first, one at a time.
fn every_note() -> Query<impl Iterator<Item = Note> + Stream<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

/// Every note, oldest first, in batches of `N`.
fn notes_by<const N: usize>()
-> Query<impl Iterator<Item = Batch<N, Note>> + Stream<Item = Batch<N, Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batched()
}

/// Every note, oldest first, in batches of two.
fn notes_in_twos() -> Query<impl Iterator<Item = Vec<Note>> + Stream<Item = Vec<Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batches(TWO)
}

pub(crate) fn ok<T, E: Debug>(items: Vec<Result<T, E>>) -> Vec<T> {
    items
        .into_iter()
        .collect::<Result<_, _>>()
        .expect("every item reads")
}

fn assert_busy<T: Debug, E: Debug>(result: Result<T, E>, what: &str) {
    match result {
        Ok(value) => panic!("{what}: expected TxError::Busy, got Ok({value:?})"),
        Err(error) => {
            let error = format!("{error:?}");

            assert!(error.contains("Busy"), "{what}: {error}");
        }
    }
}

/// Reading a stream without `StreamExt`.
mod poll {
    use std::future::poll_fn;
    use std::pin::Pin;

    use super::Stream;

    pub async fn next<S: Stream + Unpin>(items: &mut S) -> Option<S::Item> {
        poll_fn(|cx| Pin::new(&mut *items).poll_next(cx)).await
    }

    pub async fn collect<S: Stream + Unpin>(mut items: S) -> Vec<S::Item> {
        let mut out = Vec::new();

        while let Some(item) = next(&mut items).await {
            out.push(item);
        }

        out
    }
}

/// Reading an iterator, named as `poll` names reading a stream.
mod iterate {
    pub fn next<I: Iterator>(items: &mut I) -> Option<I::Item> {
        items.next()
    }

    pub fn collect<I: Iterator>(items: I) -> Vec<I::Item> {
        items.collect()
    }
}

macro_rules! rows_cases {
    ($mode:ident, $read:ident, $reader:ident, [$($async:tt)*], [$($await:tt)*]) => {
        pub mod $mode {
            use super::*;
            use super::$read::{collect, next};
            use rupa::$mode::{Executor, Portal, Transactional};

            /// Notes read through a repository: buffered, and streamed as
            /// rows, runtime batches and fixed batches.
            #[repository]
            pub trait NoteRows {
                #[query(order_by = id)]
                $($async)* fn every(&self) -> Result<Vec<Note>, DatabaseError>;

                #[query(order_by = id)]
                fn each(&self) -> impl $reader<Item = Result<Note, DatabaseError>>;

                #[query(order_by = id, batches = $size)]
                fn in_batches(
                    &self,
                    size: NonZeroUsize,
                ) -> impl $reader<Item = Result<Vec<Note>, DatabaseError>>;

                #[query(filter = pinned == $pinned, order_by = id)]
                fn in_pairs(
                    &self,
                    pinned: bool,
                ) -> impl $reader<Item = Result<Batch<2, Note>, DatabaseError>>;
            }

            pub(super) $($async)* fn add<E: Executor>(e: &E, count: usize) {
                for title in numbered(count) {
                    insert::<Note>()
                        .value(&note(title))
                        .affected()
                        .execute(e)
                        $($await)*
                        .expect("insert");
                }
            }

            /// Rows arrive one at a time, in the query's order.
            pub $($async)* fn rows_read_every_row_in_order<E: Portal>(e: &E) {
                add(e, 3)$($await)*;

                let notes = ok(collect(every_note().execute(&e))$($await)*);

                assert_eq!(titles(notes), numbered(3));
            }

            /// Batches hold their size but the last, in both batch shapes.
            pub $($async)* fn rows_in_batches<E: Portal>(e: &E) {
                add(e, 5)$($await)*;

                let batches = ok(collect(notes_in_twos().execute(&e))$($await)*);
                let fixed = ok(collect(notes_by::<2>().execute(&e))$($await)*);

                assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
                assert_eq!(fixed.iter().map(|b| b.len()).collect::<Vec<_>>(), [2, 2, 1]);
                assert_eq!(titles(batches.into_iter().flatten()), numbered(5));
                assert_eq!(titles(fixed.into_iter().flatten()), numbered(5));

                let exact = ok(collect(notes_by::<5>().execute(&e))$($await)*);

                assert_eq!(exact.len(), 1, "five rows make one batch of five");
            }

            /// An empty result has no items, not an empty batch.
            pub $($async)* fn rows_of_an_empty_result<E: Portal>(e: &E) {
                assert!(collect(every_note().execute(&e))$($await)*.is_empty());
                assert!(collect(notes_in_twos().execute(&e))$($await)*.is_empty());
                assert!(collect(notes_by::<3>().execute(&e))$($await)*.is_empty());
            }

            /// While a result is open, other statements on the executor fail
            /// with `TxError::Busy`, and the result still reads to its end.
            pub $($async)* fn rows_make_the_executor_busy<E: Portal + Transactional>(e: &E) {
                add(e, 3)$($await)*;

                let mut open = every_note().execute(&e);
                let first = next(&mut open)$($await)*.expect("a first row");

                assert_eq!(first.expect("it reads").title, "n1");
                assert_busy(
                    select::<Note>().all().execute(e)$($await)*,
                    "a statement while a result is open",
                );
                assert_busy(e.begin()$($await)*.map(|_| ()), "begin while a result is open");

                let second = collect(every_note().execute(&e))$($await)*;

                assert_eq!(second.len(), 1, "a second result fails as its one item");
                assert_busy(second.into_iter().next().expect("one item"), "a second result");
                assert_eq!(titles(ok(collect(open)$($await)*)), ["n2", "n3"]);
            }

            /// Dropping a result before its end frees the executor at once.
            pub $($async)* fn rows_dropped_early_free_the_executor<E: Portal>(e: &E) {
                add(e, 3)$($await)*;

                {
                    let mut open = every_note().execute(&e);

                    next(&mut open)$($await)*.expect("a first row").expect("it reads");
                }

                let all = select::<Note>().all().execute(e)$($await)*.expect("runs after the drop");

                assert_eq!(all.len(), 3);
                assert_eq!(titles(ok(collect(every_note().execute(&e))$($await)*)), numbered(3));
            }

            /// A transaction streams its own writes; a result dropped inside
            /// it leaves it usable, and it commits once the result is gone.
            pub $($async)* fn rows_in_a_transaction<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                add(e, 1)$($await)*;

                let tx = e.begin()$($await)*.expect("begin");

                add(&tx, 1)$($await)*;

                {
                    let mut open = every_note().execute(&tx);

                    next(&mut open)$($await)*.expect("a first row").expect("it reads");
                    assert_busy(
                        select::<Note>().all().execute(&tx)$($await)*,
                        "a statement in the transaction while its result is open",
                    );
                }

                let seen = ok(collect(every_note().execute(&tx))$($await)*);

                assert_eq!(seen.len(), 2, "the transaction sees its own write");

                tx.commit()$($await)*.expect("commit after the result is gone");

                assert_eq!(collect(every_note().execute(&e))$($await)*.len(), 2);
            }

            /// Batches read inside a transaction (where PostgreSQL fetches
            /// them through a server-side cursor) are the ones read outside
            /// it, an exact multiple of the batch size included; one dropped
            /// early leaves the transaction usable.
            pub $($async)* fn rows_in_batches_in_a_transaction<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                add(e, 5)$($await)*;

                let outside = ok(collect(notes_in_twos().execute(&e))$($await)*);
                let tx = e.begin()$($await)*.expect("begin");
                let inside = ok(collect(notes_in_twos().execute(&tx))$($await)*);
                let fixed = ok(collect(notes_by::<2>().execute(&tx))$($await)*);
                let exact = ok(collect(notes_by::<5>().execute(&tx))$($await)*);

                assert_eq!(inside, outside, "the same batches in and out of a transaction");
                assert_eq!(fixed.iter().map(|b| b.len()).collect::<Vec<_>>(), [2, 2, 1]);
                assert_eq!(titles(fixed.into_iter().flatten()), numbered(5));
                assert_eq!(exact.len(), 1, "five rows make one batch of five");

                {
                    let mut open = notes_in_twos().execute(&tx);
                    let first = next(&mut open)$($await)*.expect("a first batch");

                    assert_eq!(titles(first.expect("it reads")), numbered(2));
                    assert_busy(
                        select::<Note>().all().execute(&tx)$($await)*,
                        "a statement in the transaction while its batches are open",
                    );
                }

                add(&tx, 1)$($await)*;

                let six = ok(collect(notes_by::<3>().execute(&tx))$($await)*);

                assert_eq!(six.iter().map(|b| b.len()).collect::<Vec<_>>(), [3, 3]);
                tx.commit()$($await)*.expect("commit after the batches are gone");
                assert_eq!(collect(every_note().execute(&e))$($await)*.len(), 6);
            }

            /// On a pool each result checks out a connection of its own:
            /// a statement runs beside an open result instead of failing
            /// with `Busy`, and two results read side by side.
            pub $($async)* fn rows_side_by_side_on_a_pool<E: Portal>(pool: &E) {
                add(pool, 3)$($await)*;

                let mut one = every_note().execute(&pool);
                let first = next(&mut one)$($await)*.expect("a first row").expect("it reads");
                let all = select::<Note>().all().execute(pool)$($await)*.expect("runs beside it");
                let mut two = notes_in_twos().execute(&pool);
                let pair = next(&mut two)$($await)*.expect("a first batch").expect("it reads");

                assert_eq!(first.title, "n1");
                assert_eq!(all.len(), 3);
                assert_eq!(titles(pair), numbered(2));
                assert_eq!(titles(ok(collect(one)$($await)*)), ["n2", "n3"]);
                assert_eq!(titles(ok(collect(two)$($await)*).into_iter().flatten()), ["n3"]);
            }

            /// A repository's streamed methods read rows, runtime batches
            /// and fixed batches, on the concrete repository and, boxed,
            /// through `&dyn`.
            pub $($async)* fn rows_through_a_repository<E: Portal + Transactional>(e: &E) {
                add(e, 5)$($await)*;

                let repo = NoteRowsRepo::new(e);
                let dynamic: &dyn NoteRows = &repo;
                let rows = ok(collect(repo.each())$($await)*);
                let batches = ok(collect(repo.in_batches(TWO))$($await)*);
                let pairs = ok(collect(repo.in_pairs(false))$($await)*);
                let boxed = ok(collect(dynamic.each())$($await)*);
                let boxed_pairs = ok(collect(dynamic.in_pairs(false))$($await)*);

                assert_eq!(titles(rows), numbered(5));
                assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
                assert_eq!(pairs.iter().map(|b| b.len()).collect::<Vec<_>>(), [2, 2, 1]);
                assert_eq!(titles(batches.into_iter().flatten()), numbered(5));
                assert_eq!(titles(boxed), numbered(5));
                assert_eq!(boxed_pairs.len(), 3);
            }

            /// While a repository's stream is open, its other methods fail
            /// with `TxError::Busy`; dropped early, it frees the connection.
            pub $($async)* fn rows_make_the_repository_busy<E: Portal + Transactional>(e: &E) {
                add(e, 3)$($await)*;

                let repo = NoteRowsRepo::new(e);

                {
                    let mut open = repo.each();
                    let first = next(&mut open)$($await)*.expect("a first row");

                    assert_eq!(first.expect("it reads").title, "n1");
                    assert_busy(repo.every()$($await)*, "a method while a stream is open");
                }

                let all = repo.every()$($await)*.expect("runs after the drop");

                assert_eq!(titles(all), numbered(3));
            }

            /// A repository trait object streams on a borrowed transaction,
            /// `repo.tx(&tx)`, which sees the transaction's own writes.
            pub $($async)* fn rows_through_a_borrowed_transaction<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                add(e, 2)$($await)*;

                let repo = NoteRowsRepo::new(e);
                let dynamic: &dyn NoteRows = &repo;
                let tx = e.begin()$($await)*.expect("begin");

                add(&tx, 1)$($await)*;

                {
                    let on = dynamic.tx(&tx);
                    let rows = ok(collect(on.each())$($await)*);
                    let batches = ok(collect(on.in_batches(TWO))$($await)*);
                    let mut open = on.each();

                    next(&mut open)$($await)*.expect("a first row").expect("it reads");
                    assert_busy(on.every()$($await)*, "a borrowed method while a stream is open");
                    assert_eq!(rows.len(), 3, "the transaction sees its own write");
                    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
                }

                tx.commit()$($await)*.expect("commit after the stream is gone");
                assert_eq!(ok(collect(repo.each())$($await)*).len(), 3);
            }
        }
    };
}

rows_cases!(sync, iterate, Iterator, [], []);
rows_cases!(asynchronous, poll, Stream, [async], [.await]);

/// The case for one connection shared as a pool of one
/// (`Database::single`), whose streams wait instead of failing with `Busy`.
pub mod single {
    use std::future::{Future, poll_fn};
    use std::pin::{Pin, pin};
    use std::task::Poll;

    use rupa::Database;
    use rupa::asynchronous::{Transaction, Transactional};

    use super::poll::{collect, next};
    use super::*;

    /// Whether `future`'s next poll leaves it pending.
    async fn pending<F: Future>(mut future: Pin<&mut F>) -> bool {
        poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx).is_pending())).await
    }

    /// A stream holds the one connection until it is dropped: a statement
    /// and a transaction beside it wait instead of failing with `Busy`, and
    /// run once it is gone; a stream dropped early frees the connection.
    pub async fn rows_hold_a_single_connection(db: &Database) {
        asynchronous::add(db, 3).await;

        let mut open = every_note().execute(db);
        let first = next(&mut open).await.expect("a first row");
        let mut beside = pin!(select::<Note>().all().execute(db));
        let mut begin = pin!(db.begin());

        assert_eq!(first.expect("it reads").title, "n1");
        assert_eq!(db.status().idle, 0, "the stream holds the connection");
        assert!(pending(beside.as_mut()).await, "a statement waits");
        assert!(pending(begin.as_mut()).await, "a transaction waits");
        assert_eq!(titles(ok(collect(open).await)), ["n2", "n3"]);
        assert_eq!(beside.await.expect("runs once the stream is gone").len(), 3);

        let tx = begin.await.expect("begins once the statement is done");

        tx.commit().await.expect("commit");

        {
            let mut early = notes_in_twos().execute(db);

            next(&mut early)
                .await
                .expect("a first batch")
                .expect("it reads");
        }

        assert_eq!(
            db.status().idle,
            1,
            "dropped early, it frees the connection"
        );
        assert_eq!(
            titles(ok(collect(every_note().execute(db)).await)),
            numbered(3)
        );
    }
}
