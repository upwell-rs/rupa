//! A named PostgreSQL enum compares with `pg_catalog`'s operators, whatever
//! operator for the type the search path holds.

use rupa::core::ScalarColumn as _;
use rupa::core::builder::get_slots;
use rupa::core::prepared::StaticQuery;

use super::enums::{MOVE_FROM, domain_ids, order_ids, seed_rows};
use super::statics::run;
use super::*;
use crate::enum_fixture::{DomainOrder, Order, Status, StatusNote, domain_orders, orders};
use crate::planted::{Operands, PLANTED_CALLS};

/// A status note by its enum id, built once: the id is a slot.
static NOTE: StaticQuery<Option<StatusNote>> = StaticQuery::new(get_slots::<StatusNote>);

/// Runs `sql`, one statement.
pub(super) async fn statement<E: Executor>(e: &E, sql: String) {
    raw()
        .sql_unchecked(sql)
        .affected()
        .execute(e)
        .await
        .expect("a planted-operator statement runs");
}

/// How many times a planted operator ran.
pub(super) async fn planted_calls<E: Executor>(e: &E) -> i64 {
    let calls = raw()
        .sql(PLANTED_CALLS)
        .rows::<Vec<i64>>()
        .execute(e)
        .await
        .expect("the planted calls count");

    calls.first().copied().expect("a count")
}

/// The domains over [`Status`] of the fixture, quoted.
const DOMAINS: [&str; 2] = [
    r#""Order Types".any_status"#,
    r#""Order Types".known_status"#,
];

/// Filters, `IN` and `NOT IN`, a comparison of two columns, a subquery, an
/// id given and an id in a slot, and a statement built once all compare a
/// named enum with `pg_catalog`'s operators: an exact `=` for the type
/// planted on the search path, which a bare `=` would choose, never runs.
/// The same holds for columns of domains over it, cast to the enum.
pub async fn case_a_named_enum_never_calls_a_planted_operator<E: Executor>(e: &E) {
    if e.dialect().id() != DialectId::Postgres {
        return;
    }

    let [any_status, known_status] = DOMAINS;
    let names = [
        Status::TYPE.name.expect("a named type").quoted(),
        any_status,
        known_status,
    ];
    let operands = Operands(&names);
    let note = StatusNote {
        status: Status::Done,
        note: "shipped".into(),
        size: None,
    };
    let noted = select::<StatusNote>().column(StatusNote::STATUS);

    seed_rows(e, &orders()).await;
    seed_rows(e, std::slice::from_ref(&note)).await;
    seed_rows(e, &domain_orders()).await;
    statement(e, operands.plant()).await;

    let equal = order_ids(e, Order::STATUS.eq(Status::New)).await;
    let unequal = order_ids(e, Order::STATUS.ne(Status::New)).await;
    let among = order_ids(e, Order::STATUS.in_([Status::Paused, Status::New])).await;
    let outside = order_ids(e, Order::STATUS.not_in([Status::Paused, Status::New])).await;
    let columns = order_ids(e, Order::PREVIOUS.eq(Order::STATUS)).await;
    let queried = order_ids(e, Order::STATUS.in_(noted)).await;
    let found = get::<StatusNote>(&Status::Done)
        .execute(e)
        .await
        .expect("a get by an enum");
    let slotted = run(e, &NOTE, &[Status::Done.to_value_ref()]).await;
    let domains = [
        DomainOrder::STATUS.eq(Status::New),
        DomainOrder::STATUS.not_in([Status::Paused, Status::New]),
        DomainOrder::PREVIOUS.eq(DomainOrder::STATUS),
        DomainOrder::PREVIOUS.in_(select::<DomainOrder>().column(DomainOrder::STATUS)),
    ];
    let mut domain_found = Vec::new();

    for condition in domains {
        domain_found.push(domain_ids(e, condition).await.expect("a domain compares"));
    }

    let moved = run(
        e,
        &MOVE_FROM,
        &[Status::Done.to_value_ref(), Status::New.to_value_ref()],
    )
    .await;
    let ran = planted_calls(e).await;

    statement(
        e,
        "SELECT count(*) FROM conformance.orders WHERE status = 'new'".to_owned(),
    )
    .await;

    let bare = planted_calls(e).await;

    statement(
        e,
        r#"SELECT count(*) FROM conformance.domain_orders
           WHERE status = CAST('new' AS "Order Types"."order ""status""")"#
            .to_owned(),
    )
    .await;

    let bare_domain = planted_calls(e).await;

    statement(e, operands.unplant()).await;

    assert_eq!(ran, 0, "a planted operator ran");
    assert!(bare > 0, "a bare `=` calls the planted operator");
    assert!(
        bare_domain > bare,
        "a bare `=` of a domain calls the planted operator"
    );
    assert_eq!(equal, [1]);
    assert_eq!(unequal, [2, 3, 4]);
    assert_eq!(among, [1, 3]);
    assert_eq!(outside, [2, 4]);
    assert_eq!(columns, [] as [i64; 0]);
    assert_eq!(queried, [4]);
    assert_eq!(found.as_ref(), Some(&note));
    assert_eq!(slotted, Some(note));
    assert_eq!(moved, 1);
    assert_eq!(domain_found, [vec![1], vec![2, 4], vec![], vec![2, 3, 4]]);
}
