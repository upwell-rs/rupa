//! Subqueries: `IN`, `NOT IN`, `EXISTS` and scalar subqueries, over items
//! 1 to 4 and their reviews (10 and 11 on item 1, 12 on item 3).

use rupa::ErrorKind;
use rupa::core::{IntoExpr, Within};
use rupa::sql::SubqueryRefusal;

use super::*;

/// The ids of the items `cond` keeps, in order.
async fn kept<E: Executor>(e: &E, cond: impl IntoExpr<bool, Scope: Within<Item>>) -> Vec<i64> {
    select::<Item>()
        .filter(cond)
        .order_by(Item::ID.asc())
        .column(Item::ID)
        .execute(e)
        .await
        .expect("select")
}

/// The ids of the items that have a review.
fn reviewed() -> Query<Vec<i64>> {
    select::<Review>().column(Review::ITEM_ID)
}

pub async fn case_subquery_in_and_not_in<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let no_review = || {
        select::<Review>()
            .filter(Review::STARS.gt(5))
            .column(Review::ITEM_ID)
    };
    let labels = |id: i64| select::<Item>().filter(Item::ID.gt(id)).column(Item::LABEL);
    let known_labels = select::<Item>()
        .filter(Item::LABEL.is_not_null())
        .column(Item::LABEL);

    assert_eq!(kept(e, Item::ID.in_(reviewed())).await, [1, 3]);
    assert_eq!(kept(e, Item::ID.not_in(reviewed())).await, [2, 4]);
    assert_eq!(
        kept(e, Item::ID.in_(no_review())).await,
        Vec::<i64>::new(),
        "IN of no row is false"
    );
    assert_eq!(
        kept(e, Item::ID.not_in(no_review())).await,
        [1, 2, 3, 4],
        "NOT IN of no row is true"
    );
    assert_eq!(
        kept(e, Item::NAME.not_in(labels(1))).await,
        Vec::<i64>::new(),
        "NOT IN of a NULL and no match is NULL, not true"
    );
    assert_eq!(
        kept(e, Item::LABEL.in_(labels(2))).await,
        [3],
        "IN of a NULL and a match is true"
    );
    assert_eq!(kept(e, Item::NAME.not_in(known_labels)).await, [1, 2, 3, 4]);
}

pub async fn case_subquery_exists<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let stars = |n: i32| select::<Review>().filter(Review::STARS.ge(n));
    let reviewed_twice = |n: i64| {
        select::<Review>()
            .group_by(Review::ITEM_ID)
            .having(count_all().ge(n))
    };
    let reviews = |n: i64| select::<Review>().having(count_all().ge(n));

    assert_eq!(kept(e, exists(stars(5))).await, [1, 2, 3, 4]);
    assert_eq!(kept(e, exists(stars(6))).await, Vec::<i64>::new());
    assert_eq!(kept(e, not_exists(stars(6))).await, [1, 2, 3, 4]);
    assert_eq!(kept(e, not_exists(stars(5))).await, Vec::<i64>::new());
    assert_eq!(
        kept(e, exists(reviewed_twice(2))).await,
        [1, 2, 3, 4],
        "a group with two rows"
    );
    assert_eq!(kept(e, exists(reviewed_twice(3))).await, Vec::<i64>::new());
    assert_eq!(
        kept(e, exists(reviews(3))).await,
        [1, 2, 3, 4],
        "the one group a HAVING makes"
    );
    assert_eq!(kept(e, exists(reviews(4))).await, Vec::<i64>::new());
    assert_eq!(
        kept(e, exists(select::<Review>().limit(5).offset(3))).await,
        Vec::<i64>::new(),
        "paging is kept"
    );
    assert_eq!(
        kept(e, Item::ACTIVE.eq(false).or(not_exists(reviewed()))).await,
        [2],
        "combined with the statement's own conditions"
    );
}

pub async fn case_scalar_subquery<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let name_of = |id: i64| select::<Item>().filter(Item::ID.eq(id)).column(Item::NAME);
    let most = select::<Item>().column(max(Item::QTY));
    let first_review = select::<Review>()
        .order_by(Review::ID.asc())
        .limit(1)
        .column(Review::ITEM_ID);
    let counted = select::<Item>()
        .filter(Item::ID.eq(1))
        .column(scalar(select::<Review>().column(count_all())))
        .execute(e)
        .await
        .expect("a projected scalar subquery");

    assert_eq!(kept(e, Item::QTY.eq(scalar(most))).await, [2]);
    assert_eq!(kept(e, Item::NAME.eq(scalar(name_of(3)))).await, [3]);
    assert_eq!(kept(e, Item::ID.eq(scalar(first_review))).await, [1]);
    assert_eq!(
        kept(e, Item::NAME.eq(scalar(name_of(99)))).await,
        Vec::<i64>::new(),
        "no row is NULL"
    );
    assert_eq!(
        kept(e, scalar(name_of(99)).is_null()).await,
        [1, 2, 3, 4],
        "no row is NULL"
    );
    assert_eq!(counted, [Some(3)]);
}

/// More than one row fails the statement on the databases that check it,
/// as `TooManyRows`. SQLite would take the first row, so rupa refuses to
/// render a scalar subquery it cannot prove yields at most one.
pub async fn case_a_scalar_subquery_of_several_rows_fails<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let several = select::<Item>()
        .filter(Item::ID.eq(scalar(reviewed())))
        .all()
        .execute(e)
        .await
        .map_err(ExecError::into_error)
        .expect_err("a scalar subquery of three rows");

    match e.dialect().id() {
        DialectId::Sqlite => assert!(
            several
                .to_string()
                .contains(&SubqueryRefusal::ScalarRows.to_string()),
            "{several}"
        ),
        _ => assert_eq!(several.kind(), ErrorKind::TooManyRows, "{several}"),
    }
}
