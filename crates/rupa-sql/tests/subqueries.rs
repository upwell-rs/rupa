//! Subqueries: `EXISTS`, `IN` and scalar subqueries, one snapshot per
//! dialect over the same cases, and the refusals.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use std::fmt::Write as _;

use fixtures::User;
use rupa_core::ir::{ExprNode, FromClause, Select, Statement, Subquery, SubqueryKind, TableRef};
use rupa_core::prelude::*;
use rupa_core::{Dialect, DialectId, MySql, Postgres, SqlType, Sqlite};
use rupa_sql::{RenderCache, RenderError, SubqueryRefusal, render, render_query};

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

/// The ids of the active users.
fn active_ids() -> Query<Vec<i64>> {
    select::<User>()
        .filter(User::ACTIVE.eq(true))
        .column(User::ID)
}

/// The nicknames of the users created after id 10: a nullable column.
fn nicknames() -> Query<Vec<Option<String>>> {
    select::<User>()
        .filter(User::ID.gt(10))
        .column(User::NICKNAME)
}

fn cases(d: &dyn Dialect) -> String {
    let all: Vec<(&str, String)> = vec![
        (
            "in, with parameters numbered around the subquery",
            show(
                &select::<User>()
                    .filter(User::EMAIL.ne("root"))
                    .filter(User::ID.in_(active_ids()))
                    .filter(User::ID.lt(100))
                    .all(),
                d,
            ),
        ),
        (
            "not in over a nullable column",
            show(
                &select::<User>()
                    .filter(User::NICKNAME.not_in(nicknames()))
                    .all(),
                d,
            ),
        ),
        (
            "exists",
            show(
                &select::<User>()
                    .filter(exists(select::<User>().filter(User::ACTIVE.eq(false))))
                    .count(),
                d,
            ),
        ),
        (
            "not exists, negated",
            show(
                &select::<User>()
                    .filter(!not_exists(select::<User>().filter(User::ID.eq(7))))
                    .all(),
                d,
            ),
        ),
        (
            "exists of a grouped select",
            show(
                &select::<User>()
                    .filter(exists(
                        select::<User>()
                            .group_by(User::EMAIL)
                            .having(count_all().gt(1)),
                    ))
                    .exists(),
                d,
            ),
        ),
        (
            "exists of the one group a having makes",
            show(
                &select::<User>()
                    .filter(exists(select::<User>().having(count_all().gt(1))))
                    .all(),
                d,
            ),
        ),
        (
            "scalar of an aggregate",
            show(
                &select::<User>()
                    .filter(User::ID.eq(scalar(select::<User>().column(max(User::ID)))))
                    .all(),
                d,
            ),
        ),
        (
            "scalar on the primary key",
            show(
                &select::<User>()
                    .filter(User::EMAIL.eq(scalar(
                        select::<User>().filter(User::ID.eq(1)).column(User::EMAIL),
                    )))
                    .all(),
                d,
            ),
        ),
        (
            "scalar limited to one row",
            show(
                &select::<User>()
                    .filter(
                        User::EMAIL.eq(scalar(
                            select::<User>()
                                .order_by(User::ID.asc())
                                .limit(1)
                                .column(User::EMAIL),
                        )),
                    )
                    .all(),
                d,
            ),
        ),
        (
            "scalar of many rows",
            show(
                &select::<User>()
                    .filter(User::EMAIL.eq(scalar(select::<User>().column(User::EMAIL))))
                    .all(),
                d,
            ),
        ),
        (
            "scalar projected",
            show(
                &select::<User>().column(scalar(select::<User>().column(count_all()))),
                d,
            ),
        ),
        (
            "nested subqueries",
            show(
                &select::<User>()
                    .filter(
                        User::ID.in_(
                            select::<User>()
                                .filter(User::ID.not_in(active_ids()))
                                .column(User::ID),
                        ),
                    )
                    .all(),
                d,
            ),
        ),
        (
            "in a join: the subquery is not qualified by the join's aliases",
            show(
                &select::<User>()
                    .inner_join_on::<User>(|(a, b)| b.col(User::ID).eq(a.col(User::ID)))
                    .filter(|(a, _)| a.col(User::ID).in_(active_ids()))
                    .column(|(_, b)| b.col(User::EMAIL)),
                d,
            ),
        ),
        (
            "a join in a subquery",
            show(
                &select::<User>()
                    .filter(
                        User::ID.in_(
                            select::<User>()
                                .inner_join_on::<User>(|(a, b)| b.col(User::ID).eq(a.col(User::ID)))
                                .filter(|(_, b)| b.col(User::ACTIVE).eq(true))
                                .column(|(a, _)| a.col(User::ID)),
                        ),
                    )
                    .all(),
                d,
            ),
        ),
        (
            "in a delete",
            show(
                &delete::<User>()
                    .filter(User::ID.not_in(active_ids()))
                    .affected(),
                d,
            ),
        ),
        (
            "in an update",
            show(
                &update::<User>()
                    .set(User::ACTIVE, &false)
                    .filter(exists(select::<User>().filter(User::ID.eq(1))))
                    .affected(),
                d,
            ),
        ),
    ];

    let mut out = String::new();
    for (name, sql) in all {
        let _ = writeln!(out, "-- {name}\n{sql}\n");
    }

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
fn sqlite_refuses_a_scalar_subquery_of_many_rows() {
    let q = select::<User>()
        .filter(User::EMAIL.eq(scalar(select::<User>().column(User::EMAIL))))
        .all();

    assert!(matches!(
        render_query(&q, &Sqlite),
        Err(RenderError::Subquery {
            dialect: DialectId::Sqlite,
            refusal: SubqueryRefusal::ScalarRows,
        })
    ));
    assert!(render_query(&q, &Postgres).is_ok());
    assert!(render_query(&q, &MySql).is_ok());
}

/// `SELECT .. WHERE <kind> (<query>)` over a hand-built nested statement.
fn nested(query: Statement) -> Statement {
    let tested = ExprNode::Subquery(Box::new(Subquery::new(SubqueryKind::Exists, query)));

    Statement::Select(Select {
        from: FromClause::Table(TableRef::new("users")),
        projection: vec![ExprNode::Param(rupa_core::Value::I64(1))],
        filter: Some(tested),
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

#[test]
fn only_a_select_or_raw_sql_nests() {
    let delete = delete::<User>().by_id(&7).affected().into_statement();
    let raw = raw()
        .sql("SELECT 1 WHERE 1 = ")
        .bind(2i64)
        .rows::<Vec<User>>()
        .into_statement();

    assert!(matches!(
        render(&nested(delete), &Postgres),
        Err(RenderError::Subquery {
            refusal: SubqueryRefusal::Statement {
                statement: "DELETE"
            },
            ..
        })
    ));

    let rendered = render(&nested(raw), &Postgres).expect("raw SQL nests");

    assert_eq!(
        rendered.sql,
        r#"SELECT $1 FROM "users" WHERE EXISTS (SELECT 1 WHERE 1 = $2)"#
    );
}

#[test]
fn the_scalar_row_check_is_part_of_the_cached_shape() {
    let one = |limit: u64| {
        select::<User>()
            .filter(User::EMAIL.eq(scalar(select::<User>().limit(limit).column(User::EMAIL))))
            .all()
            .into_statement()
    };
    let cache = RenderCache::new(16);

    assert!(cache.render(&one(1), &Sqlite).is_ok());
    assert!(matches!(
        cache.render(&one(2), &Sqlite),
        Err(RenderError::Subquery {
            refusal: SubqueryRefusal::ScalarRows,
            ..
        })
    ));
    assert!(cache.render(&one(1), &Sqlite).is_ok());
}

#[test]
fn a_scalar_subquery_keeps_its_value_type() {
    let ExprNode::Subquery(subquery) = scalar(select::<User>().column(User::NICKNAME)).into_node()
    else {
        panic!("a scalar subquery is a subquery node");
    };

    assert_eq!(*subquery.kind(), SubqueryKind::Scalar(SqlType::Text));
}
