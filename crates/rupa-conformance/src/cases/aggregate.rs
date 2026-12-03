//! Aggregates, `GROUP BY` and `HAVING`, with PostgreSQL's `NULL` semantics
//! on every backend: `COUNT(x)` skips `NULL`s; `SUM`, `AVG`, `MIN` and
//! `MAX` of no rows or only `NULL`s are `NULL`.
//!
//! Items: 1 apple (qty 3, active, label red), 2 banana (qty 12, inactive),
//! 3 cherry (qty 7, active, label dark_red), 4 date (qty 0, active).

use rupa::Decimal;

use super::*;
use crate::fixture::{Price, prices};

/// What `query` returns, or a panic naming `what`.
async fn run<E: Executor, R: rupa::core::query::QueryResult + Send>(
    e: &E,
    query: Query<R>,
    what: &str,
) -> R {
    query
        .execute(e)
        .await
        .unwrap_or_else(|err| panic!("{what}: {err}"))
}

/// `COUNT(*)` of every row, of the rows a filter keeps and of none;
/// `COUNT(x)` skips `NULL`s, `COUNT(DISTINCT x)` counts each value once.
pub async fn case_count_rows_and_values<E: Executor>(e: &E) {
    seed(e).await;

    let all = run(e, select::<Item>().count(), "count").await;
    let active = run(
        e,
        select::<Item>().filter(Item::ACTIVE.eq(true)).count(),
        "filtered",
    )
    .await;
    let none = run(
        e,
        select::<Item>().filter(Item::QTY.gt(100)).count(),
        "no rows",
    )
    .await;
    let labels = run(e, select::<Item>().column(count(Item::LABEL)), "labels").await;
    let flags = run(
        e,
        select::<Item>().column(count_distinct(Item::ACTIVE)),
        "distinct",
    )
    .await;

    assert_eq!((all, active, none), (4, 3, 0));
    assert_eq!(labels, [2]);
    assert_eq!(flags, [2]);
}

/// A group per key, in key order; `HAVING` keeps the groups whose
/// aggregates pass; each aggregate has its fixed type.
pub async fn case_grouped_aggregates_and_having<E: Executor>(e: &E) {
    seed(e).await;

    let by_active = || {
        select::<Item>()
            .group_by(Item::ACTIVE)
            .order_by(Item::ACTIVE.asc())
    };
    let counts = run(e, by_active().column(count_all()), "counts").await;
    let sums = run(e, by_active().column(sum(Item::QTY)), "sums").await;
    let averages = run(e, by_active().column(avg(Item::QTY)), "averages").await;
    let first_names = run(e, by_active().column(min(Item::NAME)), "minimums").await;
    let kept = run(
        e,
        by_active()
            .having(count(Item::ID).gt(1))
            .column(max(Item::QTY)),
        "having",
    )
    .await;
    let by_sum = run(
        e,
        by_active()
            .having(sum(Item::QTY).ge(10).and(min(Item::QTY).lt(5)))
            .column(count_all()),
        "having over two aggregates",
    )
    .await;

    assert_eq!(counts, [1, 3]);
    assert_eq!(sums, [Some(12), Some(10)]);
    assert_eq!(averages.len(), 2, "{averages:?}");
    assert_eq!(averages[0], Some(12.0));
    let mean = averages[1].expect("the active items have an average");
    assert!((mean - 10.0 / 3.0).abs() < 1e-9, "{mean}");
    assert_eq!(
        first_names,
        [Some("banana".to_owned()), Some("apple".to_owned())]
    );
    assert_eq!(kept, [Some(7)]);
    assert_eq!(by_sum, [3]);
}

/// Over no rows: `COUNT` is 0, the others `NULL`, and a select with keys
/// has no groups. Over only `NULL`s: `COUNT(x)` is 0, `MAX(x)` `NULL`.
pub async fn case_aggregates_of_no_rows_and_nulls<E: Executor>(e: &E) {
    seed(e).await;

    let none = || select::<Item>().filter(Item::QTY.gt(100));
    let unlabelled = || select::<Item>().filter(Item::ID.in_([2, 4]));
    let counted = run(e, none().column(count_all()), "count of none").await;
    let summed = run(e, none().column(sum(Item::QTY)), "sum of none").await;
    let averaged = run(e, none().column(avg(Item::QTY)), "avg of none").await;
    let least = run(e, none().column(min(Item::NAME)), "min of none").await;
    let groups = run(
        e,
        none().group_by(Item::ACTIVE).column(count_all()),
        "groups of none",
    )
    .await;
    let null_count = run(e, unlabelled().column(count(Item::LABEL)), "count of nulls").await;
    let null_max = run(e, unlabelled().column(max(Item::LABEL)), "max of nulls").await;

    assert_eq!(counted, [0]);
    assert_eq!(summed, [None]);
    assert_eq!(averaged, [None]);
    assert_eq!(least, [None]);
    assert!(groups.is_empty(), "{groups:?}");
    assert_eq!(null_count, [0]);
    assert_eq!(null_max, [None]);
}

/// Grouped over a left join: an item without reviews counts none of them
/// and sums to `NULL`.
pub async fn case_aggregates_over_a_join<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let joined = || {
        select::<Item>()
            .left_join_on::<Review>(|(i, r)| r.col(Review::ITEM_ID).eq(i.col(Item::ID)))
            .group_by(|(i, _)| i.col(Item::ID))
            .order_by(|(i, _)| i.col(Item::ID).asc())
    };
    let reviews = run(
        e,
        joined().column(|(_, r)| count(r.col(Review::ID))),
        "counts",
    )
    .await;
    let stars = run(
        e,
        joined().column(|(_, r)| sum(r.col(Review::STARS))),
        "sums",
    )
    .await;
    let reviewed = run(
        e,
        joined()
            .having(|(_, r)| count(r.col(Review::ID)).ge(1))
            .column(|(i, _)| i.col(Item::ID)),
        "having",
    )
    .await;
    let rows = run(
        e,
        select::<Item>()
            .inner_join_on::<Review>(|(i, r)| r.col(Review::ITEM_ID).eq(i.col(Item::ID)))
            .count(),
        "joined count",
    )
    .await;

    assert_eq!(reviews, [2, 0, 1, 0]);
    assert_eq!(stars, [Some(7), None, Some(4), None]);
    assert_eq!(reviewed, [1, 3]);
    assert_eq!(rows, 3);
}

/// `COUNT(*) OVER ()`: on every row, the rows before `LIMIT` (groups, when
/// grouped).
pub async fn case_window_count<E: Executor>(e: &E) {
    seed(e).await;

    let paged = run(
        e,
        select::<Item>()
            .order_by(Item::ID.asc())
            .limit(2)
            .column(count_all().over()),
        "paged",
    )
    .await;
    let filtered = run(
        e,
        select::<Item>()
            .filter(Item::ACTIVE.eq(true))
            .order_by(Item::ID.asc())
            .offset(1)
            .column(count_all().over()),
        "filtered",
    )
    .await;
    let grouped = run(
        e,
        select::<Item>()
            .group_by(Item::ACTIVE)
            .column(count_all().over()),
        "grouped",
    )
    .await;

    assert_eq!(paged, [4, 4]);
    assert_eq!(filtered, [3, 3]);
    assert_eq!(grouped, [2, 2]);
}

/// `SUM` of decimals is exact on every backend (SQLite's scaled integers
/// included), and a sum with more digits than the column holds fails to
/// decode rather than round.
pub async fn case_decimal_sums_are_exact<E: Executor>(e: &E) {
    let all = prices();
    insert::<Price>()
        .values(&all)
        .affected()
        .execute(e)
        .await
        .expect("seed prices");

    let amounts = run(e, select::<Price>().column(sum(Price::AMOUNT)), "amounts").await;
    let wides = run(e, select::<Price>().column(sum(Price::WIDE)), "wides").await;
    let ratios = run(e, select::<Price>().column(sum(Price::RATIO)), "ratios").await;
    let too_wide = select::<Price>()
        .filter(Price::AMOUNT.gt("0".parse::<Decimal<6, 2>>().expect("fits")))
        .column(sum(Price::AMOUNT))
        .execute(e)
        .await;

    assert_eq!(amounts, [Some("1.5".parse().expect("fits"))]);
    assert_eq!(wides, [Some("0.0001".parse().expect("fits"))]);
    assert_eq!(ratios, [Some("0.12345".parse().expect("fits"))]);
    let error = too_wide.expect_err("10001.50 does not fit NUMERIC(6,2)");
    assert!(
        matches!(error.result_error(), Some(ResultError::Decode(_))),
        "{error}"
    );
}

/// A sum of integers past `i64` is an error on every backend, never a
/// clamped or wrapped value.
pub async fn case_an_integer_sum_past_i64_is_refused<E: Executor>(e: &E) {
    let big = |id| Item {
        id,
        ..crate::joins::item(1)
    };
    insert::<Item>()
        .values(&[big(i64::MAX), big(i64::MAX - 1)])
        .affected()
        .execute(e)
        .await
        .expect("seed large ids");

    let summed = select::<Item>().column(sum(Item::ID)).execute(e).await;

    let error = summed.expect_err("the sum does not fit an i64");
    assert!(
        !error.to_string().is_empty(),
        "an overflow is reported: {error}"
    );
}

/// `count()` of a grouped select counts its groups, `HAVING` applied and
/// ordering and paging ignored: around the select on SQL, over its units in
/// memory. No group is 0; a `HAVING` without keys is one group or none.
#[query(entity = Item, count, having = count() > $min)]
fn groups_over(min: i64) -> i64;

#[query(entity = Item, having = count() > $min)]
fn any_group_over(min: i64) -> bool;

pub async fn case_grouped_counts_count_groups<E: Executor>(e: &E) {
    seed(e).await;

    let by_label = run(e, select::<Item>().group_by(Item::LABEL).count(), "keys").await;
    let crowded = run(
        e,
        select::<Item>()
            .group_by(Item::LABEL)
            .having(count_all().gt(1))
            .order_by(Item::LABEL.asc())
            .limit(1)
            .offset(1)
            .count(),
        "having",
    )
    .await;
    let none = run(
        e,
        select::<Item>()
            .filter(Item::QTY.gt(100))
            .group_by(Item::LABEL)
            .count(),
        "no groups",
    )
    .await;
    let one = run(
        e,
        select::<Item>().having(count_all().gt(3)).count(),
        "one group",
    )
    .await;
    let dropped = run(
        e,
        select::<Item>().having(count_all().gt(4)).count(),
        "no group",
    )
    .await;
    let joined = run(
        e,
        select::<Item>()
            .inner_join_on::<Item>(|(a, b)| b.col(Item::ACTIVE).eq(a.col(Item::ACTIVE)))
            .group_by(|(a, _)| a.col(Item::ACTIVE))
            .count(),
        "joined",
    )
    .await;

    let declared = (
        run(e, groups_over(3), "declared count").await,
        run(e, groups_over(4), "declared count of none").await,
        run(e, any_group_over(3), "declared exists").await,
        run(e, any_group_over(4), "declared exists of none").await,
    );

    assert_eq!((by_label, crowded, none), (3, 1, 0));
    assert_eq!((one, dropped, joined), (1, 0, 2));
    assert_eq!(declared, (1, 0, true, false));
}
