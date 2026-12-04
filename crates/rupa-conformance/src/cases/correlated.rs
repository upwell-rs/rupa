//! Correlated subqueries: a subquery that reads the row of the statement it
//! is nested in, over items 1 to 4 (active: yes, no, yes, yes) and their
//! reviews (10 and 11 on item 1, 12 on item 3).

use rupa::core::{CorrelatedSelect, IntoExpr, Within};
use rupa::sql::{RenderError, SubqueryRefusal};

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

/// The ids of the items left, in order.
async fn left<E: Executor>(e: &E) -> Vec<i64> {
    kept(e, Item::ID.gt(0)).await
}

/// The reviews of the enclosing statement's item.
fn reviews_of_item() -> CorrelatedSelect<Review, Item> {
    select::<Review>().correlate(Review::ITEM_ID.eq(Item::ID.outer()))
}

pub async fn case_correlated_exists_and_in<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let best_of_item = reviews_of_item()
        .order_by(Review::STARS.desc())
        .limit(1)
        .column(Review::ITEM_ID);
    let same_item_again = select::<Item>()
        .correlate(Item::ID.eq(Review::ITEM_ID.outer()))
        .correlate(Item::QTY.ge(Item::QTY.outer().outer()));

    assert_eq!(kept(e, exists(reviews_of_item())).await, [1, 3]);
    assert_eq!(kept(e, not_exists(reviews_of_item())).await, [2, 4]);
    assert_eq!(
        kept(e, exists(reviews_of_item().filter(Review::STARS.lt(3)))).await,
        [1],
        "the subquery's own conditions beside the correlation"
    );
    assert_eq!(
        kept(e, Item::ID.in_(best_of_item)).await,
        [1, 3],
        "an IN subquery with a LIMIT, per enclosing row"
    );
    assert_eq!(
        kept(e, exists(reviews_of_item().filter(exists(same_item_again)))).await,
        [1, 3],
        "a subquery two levels in reads the outermost row"
    );
}

pub async fn case_correlated_scalar_subquery<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let best_stars = || reviews_of_item().column(max(Review::STARS));
    let counts = select::<Item>()
        .order_by(Item::ID.asc())
        .column(scalar(reviews_of_item().column(count_all())))
        .execute(e)
        .await
        .expect("a projected correlated scalar");

    assert_eq!(counts, [Some(2), Some(0), Some(1), Some(0)]);
    assert_eq!(
        kept(e, Item::QTY.gt(scalar(best_stars()))).await,
        [3],
        "no review is NULL, which keeps no row"
    );
    assert_eq!(
        kept(e, scalar(reviews_of_item().column(count_all())).ge(2)).await,
        [1]
    );
}

pub async fn case_correlated_update_and_delete<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let updated = update::<Item>()
        .set_expr(
            Item::QTY,
            scalar(reviews_of_item().column(max(Review::STARS))),
        )
        .filter(exists(reviews_of_item()))
        .affected()
        .execute(e)
        .await
        .expect("update from a correlated scalar");
    let qty = select::<Item>()
        .order_by(Item::ID.asc())
        .column(Item::QTY)
        .execute(e)
        .await
        .expect("read the quantities");
    let deleted = delete::<Item>()
        .filter(not_exists(reviews_of_item()))
        .affected()
        .execute(e)
        .await
        .expect("delete the items without a review");

    assert_eq!(updated, 2);
    assert_eq!(qty, [5, 12, 4, 0], "each item its own best review");
    assert_eq!(deleted, 2);
    assert_eq!(left(e).await, [1, 3]);
}

/// MySQL refuses a write whose subquery reads the target table (error
/// 1093) and an `IN` subquery with a `LIMIT` (error 1235); rupa writes
/// both as derived tables, so every backend runs them.
pub async fn case_a_write_reading_its_target<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let deactivated = update::<Item>()
        .set(Item::ACTIVE, &false)
        .filter(
            Item::ID.in_(
                select::<Item>()
                    .order_by(Item::QTY.asc())
                    .limit(1)
                    .column(Item::ID),
            ),
        )
        .affected()
        .execute(e)
        .await
        .expect("deactivate the item of the smallest quantity");
    let deleted = delete::<Item>()
        .filter(
            Item::ID.in_(
                select::<Item>()
                    .filter(Item::ACTIVE.eq(false))
                    .column(Item::ID),
            ),
        )
        .affected()
        .execute(e)
        .await
        .expect("delete the inactive items");

    assert_eq!(deactivated, 1);
    assert_eq!(deleted, 2, "item 2, and item 4 of quantity 0");
    assert_eq!(left(e).await, [1, 3]);
}

/// A correlated subquery of a write that reads the target table runs
/// everywhere but MySQL, which refuses it as written and yields wrong rows
/// for its derived table; rupa refuses to render it there.
pub async fn case_a_correlated_write_reading_its_target<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let earlier_alike = select::<Item>()
        .correlate(Item::ACTIVE.eq(Item::ACTIVE.outer()))
        .filter(Item::ID.lt(Item::ID.outer()));
    let deleted = delete::<Item>()
        .filter(exists(earlier_alike))
        .affected()
        .execute(e)
        .await;

    match e.dialect().id() {
        DialectId::MySql => {
            let error = deleted
                .map_err(ExecError::into_error)
                .expect_err("refused on MySQL");
            let refusal = RenderError::Subquery {
                dialect: DialectId::MySql,
                refusal: SubqueryRefusal::CorrelatedWriteTarget {
                    table: <Item as rupa::core::Relation>::TABLE,
                },
            };

            assert!(error.to_string().contains(&refusal.to_string()), "{error}");
            assert_eq!(left(e).await, [1, 2, 3, 4]);
        }
        _ => {
            assert_eq!(deleted.expect("delete the later duplicates"), 2);
            assert_eq!(left(e).await, [1, 2]);
        }
    }
}
