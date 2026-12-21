//! Columns of a domain over an enum, compared as the enum.

use rupa::core::ScalarColumn as _;
use rupa::core::prepared::{Placeholder, StaticQuery};

use super::enums::{domain_ids, seed_rows};
use super::statics::run;
use super::*;
use crate::enum_fixture::{DomainOrder, Status, domain_orders};

/// The ids of the orders of domains with a status, in a slot.
fn with_status() -> Query<Vec<i64>> {
    select::<DomainOrder>()
        .filter(DomainOrder::STATUS.eq(Placeholder::<Status>::new(0)))
        .order_by(DomainOrder::ID.asc())
        .column(DomainOrder::ID)
}

static WITH_STATUS: StaticQuery<Vec<i64>> = StaticQuery::new(with_status);

/// On PostgreSQL `status` is of a domain over a domain over the enum and
/// `previous` of a domain over it, which have no operators of their own;
/// rupa compares them as the enum. Filters, `IN` and `NOT IN`, two columns,
/// a subquery reading a domain and a statement built once all find their
/// rows. Without domains the columns are the enum.
pub async fn case_a_domain_over_an_enum_compares_as_the_enum<E: Executor>(e: &E) {
    let paused_status = select::<DomainOrder>()
        .filter(DomainOrder::ID.eq(3))
        .column(DomainOrder::STATUS);
    let filters = [
        ("eq", DomainOrder::STATUS.eq(Status::Paused), vec![3]),
        ("ne", DomainOrder::STATUS.ne(Status::New), vec![2, 3, 4]),
        (
            "in_",
            DomainOrder::STATUS.in_([Status::Paused, Status::New]),
            vec![1, 3],
        ),
        (
            "not_in",
            DomainOrder::STATUS.not_in([Status::Paused, Status::New]),
            vec![2, 4],
        ),
        (
            "eq of a nullable domain",
            DomainOrder::PREVIOUS.eq(Status::InProgress),
            vec![3],
        ),
        (
            "not_in of a nullable domain",
            DomainOrder::PREVIOUS.not_in([Status::New]),
            vec![3, 4],
        ),
        (
            "two columns",
            DomainOrder::PREVIOUS.eq(DomainOrder::STATUS),
            vec![],
        ),
        (
            "in_ a subquery",
            DomainOrder::PREVIOUS.in_(paused_status),
            vec![4],
        ),
    ];

    seed_rows(e, &domain_orders()).await;

    for (case, condition, expected) in filters {
        let found = domain_ids(e, condition).await.expect("a domain compares");

        assert_eq!(found, expected, "{case}");
    }

    let slotted = run(e, &WITH_STATUS, &[Status::Done.to_value_ref()]).await;

    assert_eq!(slotted, [4]);
}
