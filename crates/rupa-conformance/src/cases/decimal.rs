//! Exact decimals: round trips, ordering and filters compare numerically.

use rupa::Decimal;

use super::*;
use crate::fixture::{Price, prices};

async fn seed_prices<E: AsyncExecutor>(e: &E) {
    let all = prices();
    let n = insert::<Price>()
        .values(&all)
        .affected()
        .execute(e)
        .await
        .expect("decimals bind");

    assert_eq!(n, all.len() as u64);
}

async fn price_ids<E: AsyncExecutor>(e: &E, cond: Expr<bool>) -> Vec<i64> {
    let rows = select::<Price>()
        .filter(cond)
        .order_by(Price::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("decimals filter");

    rows.into_iter().map(|p| p.id).collect()
}

fn amount(text: &str) -> Decimal<6, 2> {
    text.parse().expect("fits NUMERIC(6,2)")
}

fn wide(text: &str) -> Decimal<18, 4> {
    text.parse().expect("fits NUMERIC(18,4)")
}

/// Every value reads back equal and at its column's scale, negatives and
/// each column's largest magnitudes included.
pub async fn case_decimals_round_trip_exactly<E: AsyncExecutor>(e: &E) {
    seed_prices(e).await;

    let all = select::<Price>()
        .order_by(Price::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("decimals decode");
    let printed: Vec<(String, String, Option<String>)> = all
        .iter()
        .map(|p| {
            (
                p.amount.to_string(),
                p.wide.to_string(),
                p.ratio.map(|r| r.to_string()),
            )
        })
        .collect();

    assert_eq!(all, prices(), "decimals must round-trip exactly");
    assert_eq!(
        printed,
        [
            ("1.50", "99999999999999.9999", Some("0.12345")),
            ("-9999.99", "-99999999999999.9999", None),
            ("9999.99", "0.0000", Some("-0.99999")),
            ("0.01", "1.0001", Some("0.00000")),
            ("-0.01", "-1.0000", Some("0.99999")),
        ]
        .map(|(a, w, r)| (a.to_owned(), w.to_owned(), r.map(str::to_owned)))
    );
}

/// Ordering, ranges and equality are numeric, whatever scale a bound value
/// was written at.
pub async fn case_decimals_order_and_filter_numerically<E: AsyncExecutor>(e: &E) {
    seed_prices(e).await;

    let ascending = select::<Price>()
        .order_by(Price::AMOUNT.asc())
        .all()
        .execute(e)
        .await
        .expect("order by a decimal");
    let by_wide = select::<Price>()
        .order_by(Price::WIDE.desc())
        .all()
        .execute(e)
        .await
        .expect("order by a wide decimal");

    assert_eq!(
        ascending.iter().map(|p| p.id).collect::<Vec<_>>(),
        [2, 5, 4, 1, 3]
    );
    assert_eq!(
        by_wide.iter().map(|p| p.id).collect::<Vec<_>>(),
        [1, 4, 3, 5, 2]
    );
    assert_eq!(price_ids(e, Price::AMOUNT.eq(amount("1.5"))).await, [1]);
    assert_eq!(price_ids(e, Price::AMOUNT.eq(amount("1.50"))).await, [1]);
    assert_eq!(
        price_ids(
            e,
            Price::AMOUNT
                .gt(amount("0"))
                .and(Price::AMOUNT.le(amount("1.5")))
        )
        .await,
        [1, 4]
    );
    assert_eq!(price_ids(e, Price::AMOUNT.lt(amount("-0.01"))).await, [2]);
    assert_eq!(
        price_ids(e, Price::AMOUNT.in_([amount("-0.01"), amount("9999.99")])).await,
        [3, 5]
    );
    assert_eq!(
        price_ids(
            e,
            Price::WIDE.ge("99999999999999.9999"
                .parse::<Decimal<18, 4>>()
                .expect("fits"))
        )
        .await,
        [1]
    );
    assert_eq!(
        price_ids(e, Price::WIDE.eq(wide("99999999999999.9999"))).await,
        [1]
    );
    assert_eq!(
        price_ids(e, Price::WIDE.eq(wide("99999999999999.9998"))).await,
        [] as [i64; 0],
        "a neighbour 1e-4 away is one double: comparisons must stay exact"
    );
    assert_eq!(price_ids(e, Price::RATIO.is_null()).await, [2]);
    assert_eq!(
        price_ids(
            e,
            Price::RATIO.lt("0".parse::<Decimal<5, 5>>().expect("fits"))
        )
        .await,
        [3]
    );
}

/// Decimals bind as filters of other statements too.
pub async fn case_decimal_values_bind_in_every_statement<E: AsyncExecutor>(e: &E) {
    seed_prices(e).await;

    let deleted = delete::<Price>()
        .filter(Price::AMOUNT.eq(amount("-9999.99")))
        .affected()
        .execute(e)
        .await
        .expect("delete by a decimal");
    let left = select::<Price>()
        .filter(Price::AMOUNT.lt(amount("0")))
        .all()
        .execute(e)
        .await
        .expect("select after delete");

    assert_eq!(deleted, 1);
    assert_eq!(left.iter().map(|p| p.id).collect::<Vec<_>>(), [5]);
}

/// A stored value wider than its `Decimal<P, S>`, which only SQLite's
/// untyped storage admits, fails to decode with a typed error naming the
/// declared type, never rounded.
pub async fn case_a_decimal_too_wide_for_its_type_fails_to_decode<E: AsyncExecutor>(e: &E) {
    if e.dialect().id() != DialectId::Sqlite {
        return;
    }

    raw()
        .sql(
            "INSERT INTO conformance.prices (id, amount, wide, ratio) VALUES (9, 1234567, 0, NULL)",
        )
        .execute::<u64>()
        .execute(e)
        .await
        .expect("SQLite stores any integer");

    let error = select::<Price>()
        .all()
        .execute(e)
        .await
        .expect_err("12345.67 does not fit NUMERIC(6,2)");

    assert!(
        error
            .to_string()
            .contains("12345.67 exceeds NUMERIC(6,2): more than 4 digits before the point"),
        "{error}"
    );
}
