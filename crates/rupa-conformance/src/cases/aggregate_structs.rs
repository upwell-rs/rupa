//! `#[derive(Aggregate)]` structs, through the builder and `#[query]`: one
//! struct per group, `having` and `order_by` on its fields, and `count`.
//!
//! Items 1 apple, 2 banana, 3 cherry, 4 date; apple has reviews of 5 and 2
//! stars, cherry one of 4.

use super::*;

/// Reviews per item, over a left join: an item without reviews counts
/// none and sums to `NULL`.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct ReviewsPerItem {
    #[group_by(Item::NAME)]
    name: String,
    #[count(Review::ID)]
    reviews: i64,
    #[sum(Review::STARS)]
    stars: Option<i64>,
    #[avg(Review::STARS)]
    mean: Option<f64>,
    #[max(Review::STARS)]
    best: Option<i32>,
}

/// Items per `active` flag.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct ItemsPerFlag {
    #[group_by(Item::ACTIVE)]
    active: bool,
    #[count]
    items: i64,
    #[min(Item::QTY)]
    least: Option<i32>,
}

/// Reviews per item, grouped by the item's primary key: its name and label
/// are read as is, as the key determines them.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct ReviewsPerItemId {
    #[group_by(Item::ID)]
    id: i64,
    #[from(Item::NAME)]
    name: String,
    #[from(Item::LABEL)]
    label: Option<String>,
    #[count(Review::ID)]
    reviews: i64,
}

/// Stars per reviewed item, from the reviews: grouped by the joined item's
/// primary key, whose name it reads as is.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct StarsPerReviewedItem {
    #[group_by(Item::ID)]
    item: i64,
    #[from(Item::NAME)]
    name: String,
    #[sum(Review::STARS)]
    stars: Option<i64>,
}

#[query(entity = Item, left_join = Review, order_by = name)]
fn reviews_per_item() -> Vec<ReviewsPerItem>;

#[query(entity = Item, left_join = Review, having = reviews >= 1, order_by = name desc)]
fn reviewed_by_id() -> Vec<ReviewsPerItemId>;

#[query(entity = Item, left_join = Review, having = reviews >= $min, order_by = stars desc)]
fn reviewed(min: i64) -> Vec<ReviewsPerItem>;

#[query(entity = Item, having = count() > 1)]
fn crowded_flags() -> Vec<ItemsPerFlag>;

#[query(entity = Item, left_join = Review, having = reviews >= 1 && max(Review::stars) < $below, order_by = name)]
fn reviewed_below(below: i32) -> Vec<ReviewsPerItem>;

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

    let built = select::<Item>()
        .join::<Review>()
        .left()
        .aggregate::<ReviewsPerItem>()
        .having(ReviewsPerItem::REVIEWS.ge(1))
        .order_by(ReviewsPerItem::STARS.desc())
        .all()
        .execute(e)
        .await
        .expect("built");
    let all = reviews_per_item().execute(e).await.expect("per item");
    let declared = reviewed(1).execute(e).await.expect("declared");
    let flags = select::<Item>()
        .aggregate::<ItemsPerFlag>()
        .order_by(ItemsPerFlag::ACTIVE.asc())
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

/// A field handle and an aggregate in one condition: through the builder,
/// over a join's source handles and in `#[query]`; and the groups they
/// keep, counted.
pub async fn case_having_mixes_fields_and_aggregates<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let built = select::<Item>()
        .join::<Review>()
        .left()
        .aggregate::<ReviewsPerItem>()
        .having(ReviewsPerItem::REVIEWS.ge(1).and(min(Item::QTY).gt(5)))
        .order_by(ReviewsPerItem::NAME.asc())
        .all()
        .execute(e)
        .await
        .expect("built");
    let handles = select::<Item>()
        .join::<Review>()
        .left()
        .aggregate::<ReviewsPerItem>()
        .having_with(|(_, review)| {
            ReviewsPerItem::REVIEWS
                .ge(1)
                .and(max(review.col(Review::STARS)).lt(5))
        })
        .order_by(ReviewsPerItem::NAME.asc())
        .all()
        .execute(e)
        .await
        .expect("over source handles");
    let declared = reviewed_below(5).execute(e).await.expect("declared");
    let counted = select::<Item>()
        .aggregate::<ItemsPerFlag>()
        .having(ItemsPerFlag::ITEMS.gt(1).or(min(Item::QTY).gt(10)))
        .count()
        .execute(e)
        .await
        .expect("counted");

    assert_eq!(
        built.iter().map(summary).collect::<Vec<_>>(),
        [("cherry", 1, Some(4), Some(4))]
    );
    assert_eq!(handles, built);
    assert_eq!(declared, built);
    assert_eq!(counted, 2);
}

/// Grouping by a table's whole primary key reads any column of that table,
/// as PostgreSQL accepts: each group has one row of it.
pub async fn case_a_grouped_primary_key_determines_columns<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let built = select::<Item>()
        .join::<Review>()
        .left()
        .aggregate::<ReviewsPerItemId>()
        .order_by(ReviewsPerItemId::NAME.asc())
        .all()
        .execute(e)
        .await
        .expect("built");
    let declared = reviewed_by_id().execute(e).await.expect("declared");
    let joined_side = select::<Review>()
        .join::<Item>()
        .inner_via(Review::item())
        .aggregate::<StarsPerReviewedItem>()
        .order_by(StarsPerReviewedItem::NAME.desc())
        .all()
        .execute(e)
        .await
        .expect("joined side");
    let stocked_side = select::<Review>()
        .join::<Item>()
        .inner_via(Review::item())
        .aggregate::<StarsPerReviewedItem>()
        .having_with(|(_, item)| item.col(Item::QTY).gt(3))
        .all()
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
