//! `#[derive(Model)]`: columns, global joins and joined fields read in one
//! `SELECT`, decoded the same on every backend.

use rupa::{Cursor, CursorError, CursorPage};

use super::*;

/// An item's id, name and label.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item)]
pub struct ItemBrief {
    id: i64,
    name: String,
    label: Option<String>,
}

/// An item with the name of its one label, joined inner: an item without
/// a label is no `LabelledItem`.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item, inner_join = Label)]
pub struct LabelledItem {
    id: i64,
    #[from(Label::name)]
    tag: String,
}

/// A review with its item, joined inner, and the item again as a
/// labelled item, joined left: `None` for an item without a label, though
/// the item itself is there.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct ReviewView {
    id: i64,
    #[from(stars)]
    score: i32,
    comment: Option<String>,
    #[inner_join]
    item: ItemBrief,
    #[left_join]
    labelled: Option<LabelledItem>,
}

/// A review with its item: every join is to-one, so the review's id is
/// unique per row.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct ReviewOf {
    id: i64,
    #[inner_join]
    item: ItemBrief,
}

/// Each item with a review's stars, through a global left join: `None`
/// for an item without reviews.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item, left_join = Review)]
pub struct ItemStars {
    id: i64,
    #[from(Review::stars)]
    stars: Option<i32>,
}

/// Each item with its reviews counted, summed and their best, through a
/// global left join: grouped by the item's key, so an item without
/// reviews counts none.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item, left_join = Review)]
pub struct ItemReviews {
    id: i64,
    name: String,
    #[count(Review::id)]
    reviews: i64,
    #[sum(Review::stars)]
    stars: Option<i64>,
    #[max(Review::stars)]
    best: Option<i32>,
}

/// The reviews of each reviewed item: grouped by the joined item's key, as
/// the model reads no column of the review itself.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct StarsPerItem {
    #[inner_join]
    item: ItemBrief,
    #[count]
    reviews: i64,
    #[avg(stars)]
    mean: Option<f64>,
}

/// Reviews per item id, grouped by the `#[group_by]` field only.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct ReviewsPerItemId {
    #[group_by(item_id)]
    item: i64,
    #[count]
    reviews: i64,
}

/// Every review in one row: aggregates only, no grouping key.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct ReviewTotals {
    #[count]
    reviews: i64,
    #[min(stars)]
    worst: Option<i32>,
}

/// A review with its item's name, through a global join on a condition
/// and its alias, and the item again, joined on a condition through the
/// field.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review, inner_join = Item as product on product::id == item_id)]
pub struct ReviewOn {
    id: i64,
    #[from(product::name)]
    product_name: String,
    #[inner_join(on = item::id == item_id && !(item::name is_null))]
    item: ItemBrief,
}

#[rupa::query(filter = product::name == $name && item::id > 0, order_by = id desc)]
fn reviews_named(name: &str) -> Vec<ReviewOn>;

#[rupa::query(having = reviews > 0, order_by = reviews desc)]
fn reviewed_items() -> Vec<ItemReviews>;

#[rupa::query(
    filter = item::name != "cherry",
    order_by = item::id,
    order_by = id,
    after = $after,
    limit = 1
)]
fn good_reviews(after: Option<&Cursor>) -> CursorPage<ReviewOf>;

fn brief(id: i64) -> ItemBrief {
    let item = item(id);

    ItemBrief {
        id: item.id,
        name: item.name,
        label: item.label,
    }
}

pub(super) async fn seed_labels<E: Executor>(e: &E) {
    let label = Label {
        id: 100,
        item_id: 1,
        name: "fruit".into(),
    };

    insert::<Label>()
        .values(&[label])
        .affected()
        .execute(e)
        .await
        .expect("seed a label");
}

/// Plain, renamed and joined fields; a joined field is `None` when a table
/// its model joins inner is missing, even though its base row is there.
pub async fn case_model_fields_and_joins<E: Executor>(e: &E) {
    seed(e).await;
    seed_labels(e).await;

    let rows = select::<ReviewView>()
        .order_by(|r| r.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(
        rows,
        [
            ReviewView {
                id: 10,
                score: 5,
                comment: Some("great".into()),
                item: brief(1),
                labelled: Some(LabelledItem {
                    id: 1,
                    tag: "fruit".into()
                }),
            },
            ReviewView {
                id: 11,
                score: 2,
                comment: None,
                item: brief(1),
                labelled: Some(LabelledItem {
                    id: 1,
                    tag: "fruit".into()
                }),
            },
            ReviewView {
                id: 12,
                score: 4,
                comment: Some("ok".into()),
                item: brief(3),
                labelled: None,
            },
        ]
    );

    let rows = select::<LabelledItem>().all().execute(e).await.unwrap();

    assert_eq!(
        rows,
        [LabelledItem {
            id: 1,
            tag: "fruit".into()
        }]
    );
}

/// Filters and orderings through the handles of joined fields and of a
/// global join, and the columns of a left-joined table read as `None`.
pub async fn case_model_filters_through_handles<E: Executor>(e: &E) {
    seed(e).await;

    let rows = select::<ReviewView>()
        .filter(|r| r.item.name.eq("apple"))
        .order_by(|r| r.score.desc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = rows.iter().map(|r| r.id).collect();

    assert_eq!(ids, [10, 11]);

    let rows = select::<ItemStars>()
        .order_by(|i| i.id.asc())
        .order_by(|i| i.stars.desc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let stars: Vec<_> = rows.iter().map(|i| (i.id, i.stars)).collect();

    assert_eq!(
        stars,
        [
            (1, Some(5)),
            (1, Some(2)),
            (2, None),
            (3, Some(4)),
            (4, None)
        ]
    );

    let missing = select::<ItemStars>()
        .filter(|i| i.stars.is_null())
        .exists()
        .execute(e)
        .await
        .unwrap();

    assert!(missing);
}

/// Offset pages with their total, `count` and keyset pages count model
/// rows; a keyset over a model that joins to-many needs the joined key.
pub async fn case_model_pages<E: Executor>(e: &E) {
    seed(e).await;

    let page = select::<ReviewView>()
        .order_by(|r| r.id.asc())
        .page(Page::new(2, 0))
        .paged()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = page.items.iter().map(|r| r.id).collect();

    assert_eq!((ids, page.total), (vec![10, 11], 3));

    let all = select::<ReviewView>().count().execute(e).await.unwrap();
    let starred = select::<ReviewView>()
        .filter(|r| r.score.ge(4))
        .order_by(|r| r.id.asc())
        .page(Page::new(1, 0))
        .count()
        .execute(e)
        .await
        .unwrap();

    assert_eq!((all, starred), (page.total, 2));

    let by_id = |after: Option<&Cursor>| {
        select::<ReviewOf>()
            .order_by(|r| r.id.asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let first: CursorPage<ReviewOf> = by_id(None).execute(e).await.unwrap();
    let next = first.next.as_ref().expect("a second page");
    let second = by_id(Some(next)).execute(e).await.unwrap();
    let pages: Vec<Vec<(i64, i64)>> = [&first, &second]
        .iter()
        .map(|p| p.items.iter().map(|r| (r.id, r.item.id)).collect())
        .collect();

    assert_eq!(pages, [vec![(10, 1), (11, 1)], vec![(12, 3)]]);
    assert!(second.next.is_none());

    let error = select::<ReviewView>()
        .order_by(|r| r.id.asc())
        .limit(2)
        .cursor_page()
        .execute(e)
        .await
        .expect_err("a label is joined to-many: a review's id fixes none");

    assert!(
        matches!(
            error.result_error(),
            Some(ResultError::Cursor(CursorError::NotUnique))
        ),
        "{error:?}"
    );
}

/// Aggregate fields: grouped by the keys of the tables the other fields
/// read, by `#[group_by]` fields, or not at all; `having` on an aggregate
/// field, and handles beside plain base columns.
pub async fn case_model_aggregates<E: Executor>(e: &E) {
    let one_row = select::<ReviewTotals>().exists().execute(e).await.unwrap();

    assert!(
        one_row,
        "a model of aggregates only is one row, even over no rows"
    );

    seed(e).await;

    let rows = select::<ItemReviews>()
        .order_by(|i| i.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let counts: Vec<_> = rows
        .iter()
        .map(|i| (i.id, i.reviews, i.stars, i.best))
        .collect();

    assert_eq!(
        counts,
        [
            (1, 2, Some(7), Some(5)),
            (2, 0, None, None),
            (3, 1, Some(4), Some(4)),
            (4, 0, None, None),
        ]
    );
    assert_eq!(rows[0].name, "apple");

    let reviewed = select::<ItemReviews>()
        .having(|i| i.reviews.gt(0))
        .order_by(|i| i.reviews.desc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = reviewed.iter().map(|i| i.id).collect();

    assert_eq!(ids, [1, 3]);

    let reviewed = select::<ItemReviews>()
        .filter(|i| i.name.ne("date").and(Item::ID.lt(4)))
        .having(|i| i.reviews.ge(0).and(Item::NAME.ne("banana")))
        .order_by(|i| i.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = reviewed.iter().map(|i| i.id).collect();

    assert_eq!(ids, [1, 3]);

    let rows = select::<StarsPerItem>()
        .order_by(|s| s.item.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(
        rows,
        [
            StarsPerItem {
                item: brief(1),
                reviews: 2,
                mean: Some(3.5),
            },
            StarsPerItem {
                item: brief(3),
                reviews: 1,
                mean: Some(4.0),
            },
        ]
    );

    let rows = select::<ReviewsPerItemId>()
        .order_by(|r| r.item.asc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let counts: Vec<_> = rows.iter().map(|r| (r.item, r.reviews)).collect();

    assert_eq!(counts, [(1, 2), (3, 1)]);

    let totals = select::<ReviewTotals>().one().execute(e).await.unwrap();

    assert_eq!(
        totals,
        ReviewTotals {
            reviews: 3,
            worst: Some(2)
        }
    );
}

/// Pages of groups: the total and `count` count groups, and a keyset may
/// sort by an aggregate when the keys fix every grouping key.
pub async fn case_model_aggregate_pages<E: Executor>(e: &E) {
    seed(e).await;

    let page = select::<ItemReviews>()
        .order_by(|i| i.id.asc())
        .page(Page::new(2, 0))
        .paged()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = page.items.iter().map(|i| i.id).collect();

    assert_eq!((ids, page.total), (vec![1, 2], 4));

    let groups = select::<ItemReviews>().count().execute(e).await.unwrap();
    let reviewed = select::<ItemReviews>()
        .having(|i| i.reviews.gt(0))
        .count()
        .execute(e)
        .await
        .unwrap();
    let totals = select::<ReviewTotals>().count().execute(e).await.unwrap();

    assert_eq!((groups, reviewed, totals), (page.total, 2, 1));

    let busiest = |after: Option<&Cursor>| {
        select::<ItemReviews>()
            .order_by(|i| i.reviews.desc())
            .order_by(|i| i.id.asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let first: CursorPage<ItemReviews> = busiest(None).execute(e).await.unwrap();
    let next = first.next.as_ref().expect("a second page");
    let second = busiest(Some(next)).execute(e).await.unwrap();
    let pages: Vec<Vec<(i64, i64)>> = [&first, &second]
        .iter()
        .map(|p| p.items.iter().map(|i| (i.id, i.reviews)).collect())
        .collect();

    assert_eq!(pages, [vec![(1, 2), (3, 1)], vec![(2, 0), (4, 0)]]);
    assert!(second.next.is_none());

    let error = select::<ItemReviews>()
        .order_by(|i| i.reviews.desc())
        .limit(2)
        .cursor_page()
        .execute(e)
        .await
        .expect_err("a count tells no two items apart");

    assert!(
        matches!(
            error.result_error(),
            Some(ResultError::Cursor(CursorError::NotUnique))
        ),
        "{error:?}"
    );
}

/// Joins on conditions, and `#[query]`s that take the model from their
/// return type: filters through alias paths, `having` over aggregate
/// fields, and a cursor page.
pub async fn case_model_queries<E: Executor>(e: &E) {
    seed(e).await;

    let rows = reviews_named("apple").execute(e).await.unwrap();

    assert_eq!(
        rows,
        [11, 10].map(|id| ReviewOn {
            id,
            product_name: "apple".into(),
            item: brief(1),
        })
    );

    let rows = reviewed_items().execute(e).await.unwrap();
    let counts: Vec<_> = rows.iter().map(|i| (i.id, i.reviews)).collect();

    assert_eq!(counts, [(1, 2), (3, 1)]);

    let first = good_reviews(None).execute(e).await.unwrap();
    let ids: Vec<_> = first.items.iter().map(|r| r.id).collect();

    assert_eq!(ids, [10]);

    let cursor = first.next.expect("a next page");
    let second = good_reviews(Some(&cursor)).execute(e).await.unwrap();
    let ids: Vec<_> = second.items.iter().map(|r| r.id).collect();

    assert_eq!(ids, [11]);
}
