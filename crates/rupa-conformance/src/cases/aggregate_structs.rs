//! Models with aggregate fields, through the builder and `#[query]`: one
//! row per group, `having` and `order_by` on its fields, and `count`.
//!
//! Items 1 apple, 2 banana, 3 cherry, 4 date; apple has reviews of 5 and 2
//! stars, cherry one of 4.

use super::*;

/// Reviews per item, over a left join: an item without reviews counts
/// none and sums to `NULL`.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Item, left_join = Review)]
pub struct ReviewsPerItem {
    #[group_by(name)]
    name: String,
    #[count(Review::id)]
    reviews: i64,
    #[sum(Review::stars)]
    stars: Option<i64>,
    #[avg(Review::stars)]
    mean: Option<f64>,
    #[max(Review::stars)]
    best: Option<i32>,
}

/// Items per `active` flag.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Item)]
pub struct ItemsPerFlag {
    #[group_by(active)]
    active: bool,
    #[count]
    items: i64,
    #[min(qty)]
    least: Option<i32>,
}

/// Reviews per item, grouped by the item's primary key: its name and label
/// are read as is, as the key determines them.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Item, left_join = Review)]
pub struct ReviewsPerItemId {
    #[group_by(id)]
    id: i64,
    name: String,
    label: Option<String>,
    #[count(Review::id)]
    reviews: i64,
}

/// Stars per reviewed item, from the reviews: grouped by the joined item's
/// primary key, whose name it reads as is.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Review, inner_join = Item via Review::item)]
pub struct StarsPerReviewedItem {
    #[group_by(Item::id)]
    item: i64,
    #[from(Item::name)]
    name: String,
    #[sum(stars)]
    stars: Option<i64>,
}

#[query(order_by = name)]
fn reviews_per_item() -> Vec<ReviewsPerItem>;

#[query(having = reviews >= 1, order_by = name desc)]
fn reviewed_by_id() -> Vec<ReviewsPerItemId>;

#[query(having = reviews >= $min, order_by = stars desc)]
fn reviewed(min: i64) -> Vec<ReviewsPerItem>;

#[query(having = count() > 1)]
fn crowded_flags() -> Vec<ItemsPerFlag>;

#[query(having = reviews >= 1 && max(Review::stars) < $below, order_by = name)]
fn reviewed_below(below: i32) -> Vec<ReviewsPerItem>;

#[query(having = reviews >= 1 && min(Item::qty) > 5, order_by = name)]
fn reviewed_and_stocked() -> Vec<ReviewsPerItem>;

#[query(having = items > 1 || min(Item::qty) > 10)]
fn crowded_or_stocked() -> Vec<ItemsPerFlag>;

#[query(having = Item::qty > 3)]
fn stocked_reviewed() -> Vec<StarsPerReviewedItem>;

#[query(entity = Item, count, filter = active == true)]
fn active_items() -> i64;

/// A summary of a row, to compare compactly.
fn summary(row: &ReviewsPerItem) -> (&str, i64, Option<i64>, Option<i32>) {
    (&row.name, row.reviews, row.stars, row.best)
}

/// One struct per group from the builder and from `#[query]`; `having` and
/// `order_by` on a field render as its aggregate.
pub async fn case_aggregate_structs<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let built = select::<ReviewsPerItem>()
        .having(|r| r.reviews.ge(1))
        .order_by(|r| r.stars.desc())
        .all()
        .execute(e)
        .await
        .expect("built");
    let all = reviews_per_item().execute(e).await.expect("per item");
    let declared = reviewed(1).execute(e).await.expect("declared");
    let flags = select::<ItemsPerFlag>()
        .order_by(|r| r.active.asc())
        .all()
        .execute(e)
        .await
        .expect("flags");
    let crowded = crowded_flags().execute(e).await.expect("crowded");
    let active = active_items().execute(e).await.expect("active");

    assert_eq!(
        all.iter().map(summary).collect::<Vec<_>>(),
        [
            ("apple", 2, Some(7), Some(5)),
            ("banana", 0, None, None),
            ("cherry", 1, Some(4), Some(4)),
            ("date", 0, None, None),
        ]
    );
    assert_eq!(
        all.iter().map(|row| row.mean).collect::<Vec<_>>(),
        [Some(3.5), None, Some(4.0), None]
    );
    assert_eq!(built, declared);
    assert_eq!(
        declared.iter().map(summary).collect::<Vec<_>>(),
        [
            ("apple", 2, Some(7), Some(5)),
            ("cherry", 1, Some(4), Some(4))
        ]
    );
    assert_eq!(
        flags,
        [
            ItemsPerFlag {
                active: false,
                items: 1,
                least: Some(12),
            },
            ItemsPerFlag {
                active: true,
                items: 3,
                least: Some(0),
            },
        ]
    );
    assert_eq!(crowded, flags[1..]);
    assert_eq!(active, 3);
}

/// Fields and aggregates in one condition: two field handles through the
/// builder, a field and an aggregate of either table in `#[query]`; and the
/// groups they keep.
pub async fn case_having_mixes_fields_and_aggregates<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let built = reviewed_and_stocked().execute(e).await.expect("built");
    let handles = select::<ReviewsPerItem>()
        .having(|r| r.reviews.ge(1).and(r.best.lt(5)))
        .order_by(|r| r.name.asc())
        .all()
        .execute(e)
        .await
        .expect("over field handles");
    let declared = reviewed_below(5).execute(e).await.expect("declared");
    let kept = crowded_or_stocked().execute(e).await.expect("kept");

    assert_eq!(
        built.iter().map(summary).collect::<Vec<_>>(),
        [("cherry", 1, Some(4), Some(4))]
    );
    assert_eq!(handles, built);
    assert_eq!(declared, built);
    assert_eq!(kept.len(), 2, "{kept:?}");
}

/// Grouping by a table's whole primary key reads any column of that table,
/// as PostgreSQL accepts: each group has one row of it.
pub async fn case_a_grouped_primary_key_determines_columns<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let built = select::<ReviewsPerItemId>()
        .order_by(|r| r.name.asc())
        .all()
        .execute(e)
        .await
        .expect("built");
    let declared = reviewed_by_id().execute(e).await.expect("declared");
    let joined_side = select::<StarsPerReviewedItem>()
        .order_by(|r| r.name.desc())
        .all()
        .execute(e)
        .await
        .expect("joined side");
    let stocked_side = stocked_reviewed()
        .execute(e)
        .await
        .expect("having on the joined side");
    let names = select::<Item>()
        .group_by(Item::ID)
        .having(Item::QTY.gt(0))
        .order_by(Item::LABEL.asc())
        .order_by(Item::NAME.desc())
        .column(Item::NAME)
        .execute(e)
        .await
        .expect("plain");
    let label = |id| crate::joins::item(id).label;

    assert_eq!(
        built
            .iter()
            .map(|r| (r.id, &*r.name, r.label.clone(), r.reviews))
            .collect::<Vec<_>>(),
        [
            (1, "apple", label(1), 2),
            (2, "banana", label(2), 0),
            (3, "cherry", label(3), 1),
            (4, "date", label(4), 0),
        ]
    );
    assert_eq!(
        declared.iter().map(|r| &*r.name).collect::<Vec<_>>(),
        ["cherry", "apple"]
    );
    assert_eq!(
        joined_side,
        [
            StarsPerReviewedItem {
                item: 3,
                name: "cherry".into(),
                stars: Some(4),
            },
            StarsPerReviewedItem {
                item: 1,
                name: "apple".into(),
                stars: Some(7),
            },
        ]
    );
    assert_eq!(
        stocked_side
            .iter()
            .map(|r| (r.item, &*r.name))
            .collect::<Vec<_>>(),
        [(3, "cherry")]
    );
    assert_eq!(names, ["cherry", "apple", "banana"]);
}
