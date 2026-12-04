//! Aggregates, `GROUP BY` and `HAVING`: one snapshot per dialect over the
//! same cases, and the refusals every dialect shares.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use std::fmt::Write as _;

use fixtures::User;
use rupa_core::ir::{Aggregate, ColumnRef, ExprNode, FromClause, Select, Statement, TableRef};
use rupa_core::prelude::*;
use rupa_core::{Clause, Dialect, MySql, Postgres, SourceError, SqlType, Sqlite};
use rupa_sql::{RenderError, render, render_query};

const PRICES: TableRef = TableRef::new("prices");

fn show<R>(q: &Query<R>, d: &dyn Dialect) -> String {
    match render_query(q, d) {
        Ok(r) => {
            let mut out = r.sql;
            for (i, p) in r.params.iter().enumerate() {
                let _ = write!(out, "\n  {} = {p:?}", i + 1);
            }

            out
        }
        Err(e) => format!("error: {e:?}"),
    }
}

/// `SELECT SUM(amount) FROM prices`, over a decimal column.
fn decimal_sum() -> Statement {
    let amount = ExprNode::Column(ColumnRef::new("amount"));

    Statement::Select(Select {
        from: FromClause::Table(PRICES),
        projection: vec![ExprNode::Aggregate(Box::new(Aggregate::sum(
            amount,
            SqlType::Decimal,
        )))],
        filter: None,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

fn cases(d: &dyn Dialect) -> String {
    let all: Vec<(&str, String)> = vec![
        (
            "count",
            show(&select::<User>().filter(User::ACTIVE.eq(true)).count(), d),
        ),
        (
            "count of a column, distinct",
            show(&select::<User>().column(count_distinct(User::NICKNAME)), d),
        ),
        (
            "grouped, with having and an aggregate ordering",
            show(
                &select::<User>()
                    .filter(User::ACTIVE.eq(true))
                    .group_by(User::EMAIL)
                    .having(count(User::ID).gt(5))
                    .order_by(count(User::ID).desc())
                    .limit(10)
                    .column(User::EMAIL),
                d,
            ),
        ),
        (
            "integer sum",
            show(
                &select::<User>()
                    .having(sum(User::ID).gt(0))
                    .column(count_all()),
                d,
            ),
        ),
        (
            "average, minimum and maximum",
            show(
                &select::<User>()
                    .having(
                        avg(User::ID)
                            .gt(1.5)
                            .and(min(User::CREATED_AT).lt(max(User::CREATED_AT))),
                    )
                    .column(count_all()),
                d,
            ),
        ),
        (
            "window count",
            show(
                &select::<User>()
                    .order_by(User::ID.asc())
                    .limit(2)
                    .column(count_all().over()),
                d,
            ),
        ),
        (
            "joined and grouped",
            show(
                &select::<User>()
                    .left_join_on::<User>(|(a, b)| b.col(User::ID).eq(a.col(User::ID)))
                    .group_by(|(a, _)| a.col(User::EMAIL))
                    .having(|(_, b)| count(b.col(User::ID)).ge(2))
                    .column(|(a, _)| a.col(User::EMAIL)),
                d,
            ),
        ),
        (
            "grouped count counts groups",
            show(
                &select::<User>()
                    .filter(User::ACTIVE.eq(true))
                    .group_by(User::EMAIL)
                    .having(count(User::ID).gt(5))
                    .order_by(count(User::ID).desc())
                    .limit(10)
                    .offset(2)
                    .count(),
                d,
            ),
        ),
        (
            "count of the one group a having makes",
            show(&select::<User>().having(count_all().gt(1)).count(), d),
        ),
        (
            "joined grouped count",
            show(
                &select::<User>()
                    .left_join_on::<User>(|(a, b)| b.col(User::ID).eq(a.col(User::ID)))
                    .group_by(|(a, _)| a.col(User::EMAIL))
                    .count(),
                d,
            ),
        ),
        (
            "grouped exists",
            show(
                &select::<User>()
                    .group_by(User::EMAIL)
                    .having(count_all().gt(1))
                    .exists(),
                d,
            ),
        ),
        (
            "columns a grouped primary key determines, in and out of aggregates",
            show(
                &select::<User>()
                    .group_by(User::ID)
                    .having(User::EMAIL.ne("root"))
                    .having(count(User::EMAIL).gt(0))
                    .order_by(User::NICKNAME.asc())
                    .column(User::EMAIL),
                d,
            ),
        ),
        (
            "exists of the one group a having makes",
            show(&select::<User>().having(count_all().gt(1)).exists(), d),
        ),
    ];

    let mut out = String::new();
    for (name, sql) in all {
        let _ = writeln!(out, "-- {name}\n{sql}\n");
    }

    let sum = render(&decimal_sum(), d).map_or_else(|e| format!("error: {e:?}"), |r| r.sql);
    let _ = writeln!(out, "-- decimal sum\n{sum}");
    out
}

#[test]
fn postgres() {
    insta::assert_snapshot!(cases(&Postgres));
}

#[test]
fn mysql() {
    insta::assert_snapshot!(cases(&MySql));
}

#[test]
fn sqlite() {
    insta::assert_snapshot!(cases(&Sqlite));
}

#[test]
fn an_ungrouped_column_is_refused_before_rendering() {
    let q = select::<User>().group_by(User::ACTIVE).column(User::EMAIL);

    let refused = render_query(&q, &Postgres).expect_err("email is not grouped");

    let RenderError::Source(error) = refused else {
        panic!("expected a source error, got {refused:?}");
    };
    assert_eq!(
        *error,
        SourceError::UngroupedColumn {
            column: "email",
            row_source: rupa_core::ir::SourceId(0),
        }
    );
}

#[test]
fn an_aggregate_in_a_filter_is_refused_before_rendering() {
    let q = select::<User>()
        .filter(count(User::ID).unscoped().gt(1))
        .count();

    let refused = render_query(&q, &Postgres).expect_err("an aggregate in WHERE");

    let RenderError::Source(error) = refused else {
        panic!("expected a source error, got {refused:?}");
    };
    assert_eq!(
        *error,
        SourceError::MisplacedAggregate {
            function: rupa_core::ir::AggregateFn::Count,
            clause: Clause::Filter,
        }
    );
}
