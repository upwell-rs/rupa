//! The render cache: every cached render must equal an uncached one, with the
//! caller's own values bound.

#[path = "../../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

mod casts;
mod limits;
mod lowerings;
mod shapes;

use fixtures::User;
use rupa_core::Dialect;
use rupa_core::dialect::{MySql, Postgres, Sqlite};
use rupa_core::ir::{ColumnRef, ExprNode, FromClause, Select, Statement, TableRef};
use rupa_core::prelude::*;
use rupa_sql::{CacheStats, RenderCache, render};

const DIALECTS: [&dyn Dialect; 3] = [&Postgres, &MySql, &Sqlite];

/// Renders through `cache` and checks the result against the uncached
/// renderer, text and values.
fn check(cache: &RenderCache, statement: &Statement, dialect: &dyn Dialect) -> String {
    let cached = cache.render(statement, dialect).expect("cached render");
    let plain = render(statement, dialect).expect("render");
    assert_eq!(&*cached.sql, plain.sql, "SQL differs for {statement:?}");
    assert_eq!(
        cached.params, plain.params,
        "params differ for {statement:?}"
    );
    plain.sql
}

fn by_email(email: &str) -> Statement {
    select::<User>()
        .filter(User::EMAIL.eq(email).and(User::ACTIVE.eq(true)))
        .limit(10)
        .all()
        .into_statement()
}

fn stats(cache: &RenderCache) -> (u64, u64, u64) {
    let CacheStats {
        hits,
        misses,
        bypassed,
        ..
    } = cache.stats();
    (hits, misses, bypassed)
}

/// `SELECT a FROM t WHERE <filter>`.
fn select_a_where(filter: ExprNode) -> Statement {
    Statement::Select(Select {
        from: FromClause::Table(TableRef::new("t")),
        projection: vec![ExprNode::Column(ColumnRef::new("a"))],
        filter: Some(filter),
        group_by: Vec::new(),
        having: None,
        order_by: vec![],
        limit: None,
        offset: None,
    })
}
