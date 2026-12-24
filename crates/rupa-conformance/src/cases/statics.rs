//! Statements built once ([`StaticQuery`]): each call binds its own values,
//! borrowed, and reads and writes what the statement built with those
//! values would.

use rupa::core::ValueRef;
use rupa::core::prepared::{Placeholder, StaticQuery};
use rupa::core::query::QueryResult;

use super::*;

/// Active items other than one named, with at least some quantity: a text
/// slot, an integer slot and a value of the statement.
fn active_except() -> Query<Vec<Item>> {
    select::<Item>()
        .filter(
            Item::NAME
                .ne(Placeholder::<&str>::new(0))
                .and(Item::QTY.ge(Placeholder::<i32>::new(1)))
                .and(Item::ACTIVE.eq(true)),
        )
        .order_by(Item::ID.asc())
        .all()
}

/// Sets an item's quantity, by id.
fn restock() -> Query<u64> {
    update::<Item>()
        .set_expr(Item::QTY, Placeholder::<i32>::new(0))
        .filter(Item::ID.eq(Placeholder::<i64>::new(1)))
        .affected()
}

static ACTIVE_EXCEPT: StaticQuery<Vec<Item>> = StaticQuery::new(active_except);
static RESTOCK: StaticQuery<u64> = StaticQuery::new(restock);

/// Runs `query` with `values` in its slots.
pub(super) async fn run<E: Executor, R: QueryResult>(
    e: &E,
    query: &StaticQuery<R>,
    values: &[ValueRef<'_>],
) -> R {
    let built = query.query();
    let outcome = e
        .execute_bound(query.bind(values), built.expect())
        .await
        .expect("a statement built once runs");

    outcome.decode_for(built).expect("decodes")
}

async fn active_except_ids<E: Executor>(e: &E, name: &str, qty: i32) -> Vec<i64> {
    let values = [ValueRef::Text(name), ValueRef::I32(qty)];

    run(e, &ACTIVE_EXCEPT, &values)
        .await
        .into_iter()
        .map(|item| item.id)
        .collect()
}

/// A statement built once reads, for each call's values, what one built
/// with them does; a write built once changes what its values say.
pub async fn case_statements_built_once_bind_each_call<E: Executor>(e: &E) {
    seed(e).await;

    let name = String::from("apple");
    let expected = ids(
        e,
        Item::NAME
            .ne(name.as_str())
            .and(Item::QTY.ge(0))
            .and(Item::ACTIVE.eq(true)),
    )
    .await;

    assert_eq!(active_except_ids(e, &name, 0).await, expected);
    assert!(active_except_ids(e, "none", 1_000).await.is_empty());

    let restocked = run(e, &RESTOCK, &[ValueRef::I32(40), ValueRef::I64(1)]).await;
    let missing = run(e, &RESTOCK, &[ValueRef::I32(40), ValueRef::I64(404)]).await;

    assert_eq!(restocked, 1);
    assert_eq!(missing, 0);
    assert_eq!(ids(e, Item::QTY.eq(40)).await, [1]);
    assert_eq!(active_except_ids(e, "none", 40).await, [1]);
}

/// A call with fewer values than the statement has slots is refused before
/// anything runs.
pub async fn case_a_call_missing_a_value_is_refused<E: Executor>(e: &E) {
    seed(e).await;

    let built = RESTOCK.query();
    let refused = e
        .execute_bound(RESTOCK.bind(&[ValueRef::I32(777)]), built.expect())
        .await
        .expect_err("slot 1 has no value");

    assert!(
        matches!(
            refused.result_error(),
            Some(ResultError::Unbound(unbound)) if unbound.bound == 1
        ),
        "{refused:?}"
    );
    assert!(ids(e, Item::QTY.eq(777)).await.is_empty());
}
