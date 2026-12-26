//! `#[loaded]` fields: the rows that refer to a model's rows, read by one
//! more statement per field, the same on every backend.

use rupa::asynchronous::{Pool, TxConnection};

use super::between::{Between, Counting};
use super::models::seed_labels;
use super::*;

/// A review's id and stars.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct Stars {
    pub(crate) id: i64,
    stars: i32,
}

/// An item with its reviews, best first; its best review of four stars or
/// more; and its label, if it has one.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item)]
pub struct ItemLoaded {
    pub(crate) id: i64,
    #[loaded(order_by = stars desc)]
    pub(crate) reviews: Vec<Stars>,
    #[loaded(filter = stars >= 4, order_by = stars desc, limit = 1)]
    best: Vec<Review>,
    #[loaded]
    label: Option<Label>,
}

fn stars(id: i64) -> Stars {
    let review = review(id);

    Stars {
        id: review.id,
        stars: review.stars,
    }
}

/// Item 1's label, as `seed_labels` adds it.
fn fruit() -> Label {
    Label {
        id: 100,
        item_id: 1,
        name: "fruit".into(),
    }
}

pub(crate) fn loaded(id: i64, reviews: &[i64], best: &[i64], label: Option<Label>) -> ItemLoaded {
    ItemLoaded {
        id,
        reviews: reviews.iter().copied().map(stars).collect(),
        best: best.iter().copied().map(review).collect(),
        label,
    }
}

/// Every seeded item with its reviews and label, by id.
pub(crate) fn every_loaded() -> Vec<ItemLoaded> {
    vec![
        loaded(1, &[10, 11], &[10], Some(fruit())),
        loaded(2, &[], &[], None),
        loaded(3, &[12], &[12], None),
        loaded(4, &[], &[], None),
    ]
}

/// Every item with its reviews and label, each item with none of them
/// empty; and a page, which loads for its own rows only.
pub async fn case_model_loaded<E: Executor>(e: &E) {
    seed(e).await;
    seed_labels(e).await;

    let fruit = fruit();
    let rows = select::<ItemLoaded>()
        .order_by(|i| i.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(
        rows,
        [
            loaded(1, &[10, 11], &[10], Some(fruit)),
            loaded(2, &[], &[], None),
            loaded(3, &[12], &[12], None),
            loaded(4, &[], &[], None),
        ]
    );

    let page = select::<ItemLoaded>()
        .order_by(|i| i.id.desc())
        .page(Page::first(2))
        .paged()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(page.total, 4);
    assert_eq!(
        page.items,
        [loaded(4, &[], &[], None), loaded(3, &[12], &[12], None)]
    );
}

/// How many reviews item 1 has, as a query of the items on `conn` loads
/// them while `other` adds review `id` to it after the query's first
/// statement, in one snapshot (`snapshot`) or not.
async fn reviews_while_writing<C, W>(conn: &C, other: &W, id: i64, snapshot: bool) -> usize
where
    C: TxConnection,
    W: Executor,
{
    let late = Review {
        id,
        item_id: 1,
        stars: 1,
        comment: None,
    };
    let between = Between::new(
        conn,
        Box::pin(async move {
            insert::<Review>()
                .values(&late)
                .affected()
                .execute(other)
                .await
                .expect("a write between the statements");
        }),
    );
    let rows = select::<ItemLoaded>()
        .order_by(|i| i.id.asc())
        .all()
        .snapshot(snapshot)
        .execute(&between)
        .await
        .unwrap();

    assert!(!conn.slot().is_open(), "the snapshot ended");

    rows[0].reviews.len()
}

/// A query's `#[loaded]` fields read the database as its rows did: outside
/// a transaction, the query's statements share one read-only snapshot, so
/// a review another connection commits between them is not loaded. With
/// `snapshot(false)` it is. For a backend whose writers don't wait for an
/// open reader (PostgreSQL, MySQL, SQLite in WAL mode). MySQL runs it again
/// with `conn`'s session at `READ COMMITTED`, under which a snapshot must
/// still ask for `REPEATABLE READ`.
pub async fn loads_read_one_snapshot<C: TxConnection, W: Executor>(conn: &C, other: &W) {
    seed(conn).await;

    assert_eq!(
        reviews_while_writing(conn, other, 20, true).await,
        2,
        "the reviews of the snapshot"
    );
    assert_eq!(
        reviews_while_writing(conn, other, 21, false).await,
        4,
        "every review committed by then"
    );
}

/// A query with `#[loaded]` fields runs its rows' statement and every
/// load on one checkout of a pool, and so does a page of it. `pool` has
/// empty conformance tables.
pub async fn loads_on_one_checkout<P: Pool>(pool: P) {
    let pool = Counting::new(pool);

    seed(&pool).await;
    seed_labels(&pool).await;
    pool.take_gets();

    let rows = select::<ItemLoaded>()
        .order_by(|i| i.id.asc())
        .all()
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0], loaded(1, &[10, 11], &[10], Some(fruit())));
    assert_eq!(
        pool.take_gets(),
        1,
        "one checkout for the rows and their loads"
    );

    let page = select::<ItemLoaded>()
        .order_by(|i| i.id.asc())
        .page(Page::first(2))
        .paged()
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(page.total, 4);
    assert_eq!(page.items[0], loaded(1, &[10, 11], &[10], Some(fruit())));
    assert_eq!(
        pool.take_gets(),
        1,
        "one checkout for the page and its loads"
    );
}
