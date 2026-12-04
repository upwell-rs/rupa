//! Keyset cursor pages over joins and groups: sort keys from any source, a
//! left join's `NULL`s, a merged struct that doesn't read its keys, groups
//! sorted by an aggregate, whose cursor condition goes in `HAVING`, and a
//! child's key alone paging it joined with the parent it references.
//!
//! Items 1 apple, 2 banana, 3 cherry, 4 date; reviews 10 (apple, 5 stars),
//! 11 (apple, 2 stars) and 12 (cherry, 4 stars).

use rupa::CursorError;

use super::*;

/// Item names and review stars, merged: neither key the pages sort by is
/// one of its fields.
#[derive(Debug, PartialEq, rupa::Joined)]
pub struct NamedStars {
    #[from(Item::NAME)]
    name: String,
    #[from(Review::STARS)]
    stars: Option<i32>,
}

/// Reviews per item name, over a left join.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct ReviewsPerName {
    #[group_by(Item::NAME)]
    name: String,
    #[count(Review::ID)]
    reviews: i64,
}

#[query(
    entity = Item,
    inner_join = Review,
    order_by = Review::stars desc,
    order_by = Review::id,
    order_by = Item::id,
    after = $after,
    limit = 2
)]
fn reviewed_items(after: Option<&Cursor>) -> CursorPage<(Item, Review)>;

/// Reviews per item, grouped by the review's reference and the item's
/// name, which the reference determines through the join.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct ReviewsPerItem {
    #[group_by(Review::ITEM_ID)]
    item: i64,
    #[group_by(Item::NAME)]
    name: String,
    #[count(Review::ID)]
    reviews: i64,
}

#[query(
    entity = Review,
    inner_join = Item,
    order_by = Review::id desc,
    after = $after,
    limit = 2
)]
fn reviews_of_items(after: Option<&Cursor>) -> CursorPage<(Review, Item)>;

#[query(
    entity = Item,
    left_join = Review,
    having = reviews < 2,
    order_by = reviews desc,
    order_by = name,
    after = $after,
    limit = 1
)]
fn sparsely_reviewed(after: Option<&Cursor>) -> CursorPage<ReviewsPerName>;

/// Every page `query` returns, each row read by `key`, following every
/// page's cursor.
async fn walk<E, T, K, Q>(e: &E, query: Q, key: impl Fn(&T) -> K) -> Vec<Vec<K>>
where
    E: Executor,
    T: FromRow + Send + 'static,
    Q: Fn(Option<&Cursor>) -> Query<CursorPage<T>>,
{
    let mut pages = Vec::new();
    let mut cursor = None;

    loop {
        let page = query(cursor.as_ref()).execute(e).await.expect("a page");

        pages.push(page.items.iter().map(&key).collect());

        match page.next {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
}

/// The item and review ids of a left-joined row.
fn ids_of(row: &(Item, Option<Review>)) -> (i64, Option<i64>) {
    (row.0.id, row.1.as_ref().map(|r| r.id))
}

/// Cursors over a join walk every joined row once: sorted by both
/// sources' keys, by a left-joined column whose `NULL`s sort first
/// descending, and from a declared query.
pub async fn case_cursor_pages_over_a_join<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let by_ids = |after: Option<&Cursor>| {
        select::<Item>()
            .join::<Review>()
            .left()
            .order_by(|(item, _)| item.col(Item::ID).asc())
            .order_by(|(_, review)| review.col(Review::ID).asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let by_stars = |after: Option<&Cursor>| {
        select::<Item>()
            .join::<Review>()
            .left()
            .order_by(|(_, review)| review.col(Review::STARS).desc())
            .order_by(|(item, _)| item.col(Item::ID).asc())
            .order_by(|(_, review)| review.col(Review::ID).asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };

    assert_eq!(
        walk(e, by_ids, ids_of).await,
        [
            vec![(1, Some(10)), (1, Some(11))],
            vec![(2, None), (3, Some(12))],
            vec![(4, None)],
        ]
    );
    assert_eq!(
        walk(e, by_stars, ids_of).await,
        [
            vec![(2, None), (4, None)],
            vec![(1, Some(10)), (3, Some(12))],
            vec![(1, Some(11))],
        ]
    );
    assert_eq!(
        walk(e, reviewed_items, |(item, review)| (item.id, review.id)).await,
        [vec![(1, 10), (3, 12)], vec![(1, 11)]]
    );
}

/// A merged struct pages by keys it doesn't read: they're selected after
/// its fields.
pub async fn case_cursor_pages_of_a_merged_struct<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let named = |after: Option<&Cursor>| {
        select::<Item>()
            .join::<Review>()
            .left()
            .order_by(|(item, _)| item.col(Item::ID).desc())
            .order_by(|(_, review)| review.col(Review::ID).desc())
            .after(after)
            .limit(3)
            .into::<NamedStars>()
            .cursor_page()
    };

    assert_eq!(
        walk(e, named, |row| (row.name.clone(), row.stars)).await,
        [
            vec![
                ("date".to_owned(), None),
                ("cherry".to_owned(), Some(4)),
                ("banana".to_owned(), None),
            ],
            vec![("apple".to_owned(), Some(2)), ("apple".to_owned(), Some(5))],
        ]
    );
}

/// Cursors over groups: sorted by an aggregate, whose cursor condition is a
/// `HAVING`, and by the grouping key alone, from the builder and from a
/// declared query with its own `having`.
pub async fn case_cursor_pages_over_groups<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let by_reviews = |after: Option<&Cursor>| {
        select::<Item>()
            .join::<Review>()
            .left()
            .aggregate::<ReviewsPerName>()
            .order_by(ReviewsPerName::REVIEWS.desc())
            .order_by(ReviewsPerName::NAME.asc())
            .after(after)
            .limit(1)
            .cursor_page()
    };
    let by_name = |after: Option<&Cursor>| {
        select::<Item>()
            .join::<Review>()
            .left()
            .aggregate::<ReviewsPerName>()
            .order_by(ReviewsPerName::NAME.desc())
            .after(after)
            .limit(3)
            .cursor_page()
    };
    let named = |row: &ReviewsPerName| (row.name.clone(), row.reviews);

    assert_eq!(
        walk(e, by_reviews, named).await,
        [
            [("apple".to_owned(), 2)],
            [("cherry".to_owned(), 1)],
            [("banana".to_owned(), 0)],
            [("date".to_owned(), 0)],
        ]
    );
    assert_eq!(
        walk(e, by_name, named).await,
        [
            vec![
                ("date".to_owned(), 0),
                ("cherry".to_owned(), 1),
                ("banana".to_owned(), 0),
            ],
            vec![("apple".to_owned(), 2)],
        ]
    );
    assert_eq!(
        walk(e, sparsely_reviewed, named).await,
        [
            [("cherry".to_owned(), 1)],
            [("banana".to_owned(), 0)],
            [("date".to_owned(), 0)],
        ]
    );
}

/// A review's key fixes the item it references, so a review joined with
/// its item pages by the review's key alone, inner or left, from the
/// builder, a declared query and a group whose item name the review's
/// reference determines.
pub async fn case_cursor_pages_of_a_child_by_its_key_alone<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let inner = |after: Option<&Cursor>| {
        select::<Review>()
            .join::<Item>()
            .inner()
            .order_by(|(review, _)| review.col(Review::ID).asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let left = |after: Option<&Cursor>| {
        select::<Review>()
            .join::<Item>()
            .left()
            .order_by(|(review, _)| review.col(Review::STARS).desc())
            .order_by(|(review, _)| review.col(Review::ID).asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let per_item = |after: Option<&Cursor>| {
        select::<Review>()
            .join::<Item>()
            .inner()
            .aggregate::<ReviewsPerItem>()
            .order_by(ReviewsPerItem::ITEM.desc())
            .after(after)
            .limit(1)
            .cursor_page()
    };

    assert_eq!(
        walk(e, inner, |(review, item)| (review.id, item.id)).await,
        [vec![(10, 1), (11, 1)], vec![(12, 3)]]
    );
    assert_eq!(
        walk(e, left, |row: &(Review, Option<Item>)| (
            row.0.id,
            row.1.as_ref().map(|item| item.id)
        ))
        .await,
        [vec![(10, Some(1)), (12, Some(3))], vec![(11, Some(1))]]
    );
    assert_eq!(
        walk(e, reviews_of_items, |(review, item)| (review.id, item.id)).await,
        [vec![(12, 3), (11, 1)], vec![(10, 1)]]
    );
    assert_eq!(
        walk(e, per_item, |row| (row.item, row.name.clone(), row.reviews)).await,
        [[(3, "cherry".to_owned(), 1)], [(1, "apple".to_owned(), 2)]]
    );
}

/// Pages by a child's key alone stay put when rows are inserted on both
/// sides of the cursor: the next page starts after the last row read,
/// skips the new row before it and reads the one after it.
pub async fn case_child_key_pages_are_stable_under_inserts<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let page = |after: Option<&Cursor>| {
        select::<Review>()
            .join::<Item>()
            .inner()
            .order_by(|(review, _)| review.col(Review::ID).asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let ids = |page: &CursorPage<(Review, Item)>| -> Vec<(i64, i64)> {
        page.items
            .iter()
            .map(|(review, item)| (review.id, item.id))
            .collect()
    };
    let review = |id, item_id| Review {
        id,
        item_id,
        stars: 3,
        comment: None,
    };
    let first = page(None).execute(e).await.expect("the first page");

    insert::<Review>()
        .values(&[review(5, 2), review(13, 4)])
        .affected()
        .execute(e)
        .await
        .expect("insert around the cursor");

    let second = page(first.next.as_ref())
        .execute(e)
        .await
        .expect("the second page");

    assert_eq!(ids(&first), [(10, 1), (11, 1)]);
    assert_eq!(ids(&second), [(12, 3), (13, 4)]);
    assert_eq!(second.next, None);
}

/// Sort keys that miss a source's key, or a grouping key, and that the
/// joins don't make up for, don't tell every row apart, so the query is
/// refused before it runs. An item's key fixes none of its reviews.
pub async fn case_cursors_without_every_key_are_refused<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let joined = select::<Item>()
        .join::<Review>()
        .left()
        .order_by(|(item, _)| item.col(Item::ID).asc())
        .limit(2)
        .cursor_page()
        .execute(e)
        .await
        .expect_err("the reviews' key is missing");
    let inner = select::<Item>()
        .join::<Review>()
        .inner()
        .order_by(|(item, _)| item.col(Item::ID).asc())
        .limit(2)
        .cursor_page()
        .execute(e)
        .await
        .expect_err("an item's key fixes none of its reviews");
    let grouped = select::<Item>()
        .join::<Review>()
        .left()
        .aggregate::<ReviewsPerName>()
        .order_by(ReviewsPerName::REVIEWS.desc())
        .limit(2)
        .cursor_page()
        .execute(e)
        .await
        .expect_err("the grouping key is missing");

    for error in [joined, inner, grouped] {
        assert!(
            matches!(
                error.result_error(),
                Some(ResultError::Cursor(CursorError::NotUnique))
            ),
            "{error:?}"
        );
    }
}
