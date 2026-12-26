//! Streamed results of a model with `#[loaded]` fields (`rows_load_*`),
//! emitted for both modes by `loaded_cases!`. A stream reads a batch of
//! items, loads their reviews and label on the same connection, and only
//! then yields the batch: rows, runtime batches and fixed batches, in and
//! out of a transaction, and through a repository.

use std::ops::Deref;

use rupa::Batch;
use rupa::fetch::Stream;
use rupa::prelude::*;

use super::{TWO, ok};
use crate::fixture::{Item, Label, Review, items, reviews};
use crate::joins::{ItemLoaded, every_loaded};

/// Every item with its reviews and label, by id, one at a time.
fn every_item() -> Query<impl Iterator<Item = ItemLoaded> + Stream<Item = ItemLoaded>> {
    select::<ItemLoaded>().order_by(|i| i.id.asc()).streamed()
}

/// [`every_item`] in batches of two.
pub(crate) fn items_in_twos()
-> Query<impl Iterator<Item = Vec<ItemLoaded>> + Stream<Item = Vec<ItemLoaded>>> {
    select::<ItemLoaded>().order_by(|i| i.id.asc()).batches(TWO)
}

/// [`every_item`] in batches of `N`.
fn items_by<const N: usize>()
-> Query<impl Iterator<Item = Batch<N, ItemLoaded>> + Stream<Item = Batch<N, ItemLoaded>>> {
    select::<ItemLoaded>().order_by(|i| i.id.asc()).batched()
}

fn lens<B: Deref<Target = [ItemLoaded]>>(batches: &[B]) -> Vec<usize> {
    batches.iter().map(|b| b.len()).collect()
}

/// Review 13, three stars, the first of item 2.
fn late_review() -> Review {
    Review {
        id: 13,
        item_id: 2,
        stars: 3,
        comment: None,
    }
}

/// The ids of the reviews `item` loaded.
fn review_ids(item: &ItemLoaded) -> Vec<i64> {
    item.reviews.iter().map(|r| r.id).collect()
}

macro_rules! loaded_cases {
    ($mode:ident, $read:ident, $reader:ident, [$($async:tt)*], [$($await:tt)*]) => {
        pub mod $mode {
            use super::*;
            use crate::rows::$read::{collect, next};
            use rupa::$mode::{Executor, Portal, Transactional};

            /// Items with their reviews and label through a repository,
            /// streamed as rows, runtime batches and fixed batches.
            #[repository]
            pub trait ItemRows {
                #[query(order_by = id)]
                $($async)* fn every(&self) -> Result<Vec<ItemLoaded>, DatabaseError>;

                #[query(order_by = id)]
                fn each(&self) -> impl $reader<Item = Result<ItemLoaded, DatabaseError>>;

                #[query(order_by = id, batches = $size)]
                fn in_batches(
                    &self,
                    size: std::num::NonZeroUsize,
                ) -> impl $reader<Item = Result<Vec<ItemLoaded>, DatabaseError>>;

                #[query(order_by = id)]
                fn in_pairs(&self) -> impl $reader<Item = Result<Batch<2, ItemLoaded>, DatabaseError>>;
            }

            /// Seeds four items, three reviews and a label.
            pub(crate) $($async)* fn seed<E: Executor>(e: &E) {
                let label = Label {
                    id: 100,
                    item_id: 1,
                    name: "fruit".into(),
                };

                insert::<Item>().values(&items()).affected().execute(e)$($await)*.expect("seed items");
                insert::<Review>()
                    .values(&reviews())
                    .affected()
                    .execute(e)
                    $($await)*
                    .expect("seed reviews");
                insert::<Label>().values(&[label]).affected().execute(e)$($await)*.expect("seed a label");
            }

            /// Each item arrives with every review and its label, in the
            /// query's order, the reviews in theirs; an item with none has
            /// an empty `Vec` and no label. Batches hold their size but the
            /// last, in both batch shapes, and an empty result has no items.
            pub $($async)* fn rows_load_every_level<E: Portal>(e: &E) {
                assert!(collect(every_item().execute(&e))$($await)*.is_empty());
                assert!(collect(items_in_twos().execute(&e))$($await)*.is_empty());

                seed(e)$($await)*;

                let rows = ok(collect(every_item().execute(&e))$($await)*);
                let batches = ok(collect(items_in_twos().execute(&e))$($await)*);
                let fixed = ok(collect(items_by::<3>().execute(&e))$($await)*);

                assert_eq!(rows, every_loaded());
                assert_eq!(lens(&batches), [2, 2]);
                assert_eq!(lens(&fixed), [3, 1]);
                assert_eq!(batches.concat(), every_loaded());
                assert_eq!(fixed.into_iter().flatten().collect::<Vec<_>>(), every_loaded());
            }

            /// A stream dropped after its first batch frees the executor,
            /// and ends the snapshot its statements shared.
            pub $($async)* fn rows_load_dropped_early_free_the_executor<E: Portal>(e: &E) {
                seed(e)$($await)*;

                {
                    let mut open = items_in_twos().execute(&e);
                    let first = next(&mut open)$($await)*.expect("a first batch").expect("it reads");

                    assert_eq!(first, every_loaded()[..2]);
                }

                insert::<Review>()
                    .values(&late_review())
                    .affected()
                    .execute(e)
                    $($await)*
                    .expect("writes after the drop");

                let rows = ok(collect(every_item().execute(&e))$($await)*);

                assert_eq!(rows.len(), 4);
                assert_eq!(review_ids(&rows[1]), [13], "the review written after the drop");
            }

            /// A stream in a transaction loads the transaction's own
            /// writes, as rows and as batches, and it commits once the
            /// stream is gone.
            pub $($async)* fn rows_load_in_a_transaction<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                seed(e)$($await)*;

                let tx = e.begin()$($await)*.expect("begin");

                insert::<Review>()
                    .values(&late_review())
                    .affected()
                    .execute(&tx)
                    $($await)*
                    .expect("a write in the transaction");

                let rows = ok(collect(every_item().execute(&tx))$($await)*);
                let batches = ok(collect(items_in_twos().execute(&tx))$($await)*);

                assert_eq!(rows.len(), 4);
                assert_eq!(review_ids(&rows[1]), [13], "its own write");
                assert_eq!(batches.concat(), rows);

                tx.commit()$($await)*.expect("commit after the stream is gone");

                let after = ok(collect(every_item().execute(&e))$($await)*);

                assert_eq!(after, rows);
            }

            /// A repository's streamed methods load, on the concrete
            /// repository, through `&dyn`, and on a borrowed transaction,
            /// `repo.tx(&tx)`.
            pub $($async)* fn rows_load_through_a_repository<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                seed(e)$($await)*;

                let repo = ItemRowsRepo::new(e);
                let dynamic: &dyn ItemRows = &repo;
                let rows = ok(collect(repo.each())$($await)*);
                let boxed = ok(collect(dynamic.each())$($await)*);
                let pairs = ok(collect(dynamic.in_pairs())$($await)*);
                let tx = e.begin()$($await)*.expect("begin");
                let borrowed = ok(collect(dynamic.tx(&tx).in_batches(TWO))$($await)*);
                let every = dynamic.tx(&tx).every()$($await)*.expect("reads every item");

                tx.commit()$($await)*.expect("commit");

                assert_eq!(rows, every_loaded());
                assert_eq!(boxed, every_loaded());
                assert_eq!(lens(&pairs), [2, 2]);
                assert_eq!(pairs.into_iter().flatten().collect::<Vec<_>>(), every_loaded());
                assert_eq!(borrowed.concat(), every_loaded());
                assert_eq!(every, every_loaded());
            }
        }
    };
}

loaded_cases!(sync, iterate, Iterator, [], []);
loaded_cases!(asynchronous, poll, Stream, [async], [.await]);
