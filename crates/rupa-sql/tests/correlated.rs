//! Correlated subqueries: aliases for the statements they read, parameters
//! numbered across them, MySQL's derived tables, and the refusals. One
//! snapshot per dialect over the same cases.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use std::fmt::Write as _;

use fixtures::{Post, User};
use rupa_core::ir::{ColumnRef, ExprNode, FromClause, Select, SourceId, Statement};
use rupa_core::prelude::*;
use rupa_core::{CorrelatedSelect, Dialect, DialectId, MySql, Postgres, SourceError, Sqlite};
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

/// The posts of the enclosing statement's user.
fn posts_of_user() -> CorrelatedSelect<Post, User> {
    select::<Post>().correlate(Post::USER_ID.eq(User::ID.outer()))
}

fn cases(d: &dyn Dialect) -> String {
    let all: Vec<(&str, String)> = vec![
        (
            "exists",
            show(&select::<User>().filter(exists(posts_of_user())).all(), d),
        ),
        (
            "not exists, with parameters numbered around and inside it",
            show(
                &select::<User>()
                    .filter(User::ACTIVE.eq(true))
                    .filter(not_exists(posts_of_user().filter(Post::TITLE.ne("draft"))))
                    .filter(User::ID.lt(100))
                    .all(),
                d,
            ),
        ),
        (
            "a projected scalar of an aggregate",
            show(
                &select::<User>().column(scalar(posts_of_user().column(count_all()))),
                d,
            ),
        ),
        (
            "in",
            show(
                &select::<User>()
                    .filter(User::EMAIL.in_(posts_of_user().column(Post::TITLE)))
                    .all(),
                d,
            ),
        ),
        (
            "in with a limit: a derived table on MySQL",
            show(
                &select::<User>()
                    .filter(
                        User::EMAIL.not_in(
                            posts_of_user()
                                .order_by(Post::ID.desc())
                                .limit(1)
                                .column(Post::TITLE),
                        ),
                    )
                    .all(),
                d,
            ),
        ),
        (
            "a table correlated with itself",
            show(
                &select::<User>()
                    .filter(exists(
                        select::<User>()
                            .correlate(User::EMAIL.eq(User::EMAIL.outer()))
                            .filter(User::ID.ne(User::ID.outer())),
                    ))
                    .all(),
                d,
            ),
        ),
        (
            "a scalar on the primary key, correlated",
            show(
                &select::<Post>()
                    .filter(
                        Post::TITLE.eq(scalar(
                            select::<User>()
                                .correlate(User::ID.eq(Post::USER_ID.outer()))
                                .column(User::EMAIL),
                        )),
                    )
                    .all(),
                d,
            ),
        ),
        (
            "two levels: the innermost reads both enclosing statements",
            show(
                &select::<User>()
                    .filter(exists(
                        posts_of_user().filter(exists(
                            select::<Post>()
                                .correlate(Post::TITLE.eq(Post::TITLE.outer()))
                                .correlate(Post::USER_ID.ne(User::ID.outer().outer())),
                        )),
                    ))
                    .all(),
                d,
            ),
        ),
        (
            "in a join, through a source handle",
            show(
                &select::<User>()
                    .inner_join_on::<Post>(|(a, b)| b.col(Post::USER_ID).eq(a.col(User::ID)))
                    .filter(|(_, b)| {
                        exists(
                            select::<Post>()
                                .correlate(Post::TITLE.eq(b.col(Post::TITLE).outer()))
                                .filter(Post::ID.ne(5)),
                        )
                    })
                    .all(),
                d,
            ),
        ),
        (
            "a grouped subquery with a correlated having",
            show(
                &select::<User>()
                    .filter(exists(
                        select::<Post>()
                            .group_by(Post::USER_ID)
                            .correlate(Post::USER_ID.eq(User::ID.outer()))
                            .having(count_all().gt(1)),
                    ))
                    .all(),
                d,
            ),
        ),
        (
            "delete",
            show(
                &delete::<User>()
                    .filter(not_exists(posts_of_user()))
                    .affected(),
                d,
            ),
        ),
        (
            "update from a correlated scalar",
            show(
                &update::<Post>()
                    .set_expr(
                        Post::TITLE,
                        scalar(
                            select::<User>()
                                .correlate(User::ID.eq(Post::USER_ID.outer()))
                                .column(User::EMAIL),
                        ),
                    )
                    .affected(),
                d,
            ),
        ),
        (
            "delete reading its target, uncorrelated: a derived table on MySQL",
            show(
                &delete::<User>()
                    .filter(
                        User::ID.in_(
                            select::<User>()
                                .filter(User::ACTIVE.eq(false))
                                .column(User::ID),
                        ),
                    )
                    .affected(),
                d,
            ),
        ),
        (
            "update reading its target in a nested subquery",
            show(
                &update::<User>()
                    .set(User::ACTIVE, &false)
                    .filter(exists(
                        posts_of_user().filter(
                            Post::ID.in_(
                                select::<User>()
                                    .filter(User::ACTIVE.eq(true))
                                    .column(User::ID),
                            ),
                        ),
                    ))
                    .affected(),
                d,
            ),
        ),
        (
            "delete reading its target, correlated: refused on MySQL",
            show(
                &delete::<User>()
                    .filter(exists(
                        select::<User>()
                            .correlate(User::EMAIL.eq(User::EMAIL.outer()))
                            .filter(User::ID.lt(User::ID.outer())),
                    ))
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
fn correlated_subqueries_postgres() {
    insta::assert_snapshot!(cases(&Postgres));
}

#[test]
fn correlated_subqueries_mysql() {
    insta::assert_snapshot!(cases(&MySql));
}

#[test]
fn correlated_subqueries_sqlite() {
    insta::assert_snapshot!(cases(&Sqlite));
}

#[test]
fn a_correlated_delete_reading_its_target_is_refused_on_mysql_only() {
    let query = delete::<User>()
        .filter(exists(
            select::<User>().correlate(User::EMAIL.eq(User::EMAIL.outer())),
        ))
        .affected();

    assert!(matches!(
        render_query(&query, &MySql),
        Err(RenderError::Subquery {
            dialect: DialectId::MySql,
            refusal: SubqueryRefusal::CorrelatedWriteTarget { table },
        }) if table == <User as rupa_core::Relation>::TABLE
    ));
    assert!(render_query(&query, &Postgres).is_ok());
    assert!(render_query(&query, &Sqlite).is_ok());
}

/// A select of users whose filter is `node`.
fn users_where(node: ExprNode) -> Statement {
    Statement::Select(Select {
        from: FromClause::Table(<User as rupa_core::Relation>::TABLE),
        projection: vec![ExprNode::Column(ColumnRef::new("id"))],
        filter: Some(node),
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

#[test]
fn an_outer_column_without_an_enclosing_statement_is_refused() {
    let outer = ExprNode::Column(ColumnRef::of(SourceId(0), "id").outer());
    let statement = users_where(outer);

    let rendered = render(&statement, &Postgres).map(|_| ());
    assert!(
        matches!(&rendered, Err(RenderError::Source(e)) if *e == Box::new(
            SourceError::NoEnclosingStatement {
                column: "id",
                depth: 1,
            }
        )),
        "{rendered:?}"
    );
}

#[test]
fn the_cache_tells_a_correlated_column_from_a_local_one() {
    let cache = RenderCache::new(16);
    let local = select::<User>()
        .filter(exists(select::<Post>().filter(Post::ID.eq(Post::ID))))
        .all()
        .into_statement();
    let correlated = select::<User>()
        .filter(exists(
            select::<Post>().correlate(Post::ID.eq(User::ID.outer())),
        ))
        .all()
        .into_statement();

    let local = cache
        .render(&local, &Postgres)
        .expect("render the local column");
    let cached = cache
        .render(&correlated, &Postgres)
        .expect("render the correlated column");
    let fresh = render(&correlated, &Postgres).expect("render it uncached");

    assert_ne!(cached.sql, local.sql);
    assert_eq!(&*cached.sql, fresh.sql.as_str());
}
