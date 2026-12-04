//! A column's recorded table never changes a statement: the same SQL, the
//! same statement shape and so the same render-cache entry. It only refuses
//! a column of another table.

use std::sync::Arc;

use rupa_core::dialect::{MySql, Postgres, Sqlite};
use rupa_core::ir::{
    BinOp, ColumnRef, ExprNode, FromClause, Select, SourceId, Statement, TableRef,
};
use rupa_core::{SourceError, Value};
use rupa_sql::{RenderCache, RenderError, render};

const USERS: TableRef = TableRef::new("users");

fn by_email(column: ColumnRef, email: &str) -> Statement {
    Statement::Select(Select {
        from: FromClause::Table(USERS),
        projection: vec![ExprNode::Column(ColumnRef::new("id"))],
        filter: Some(ExprNode::Binary(
            BinOp::Eq,
            Box::new(ExprNode::Column(column)),
            Box::new(ExprNode::Value(Value::Text(email.into()))),
        )),
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

#[test]
fn a_recorded_table_renders_the_same_sql_on_every_dialect() {
    for dialect in [&Postgres as &dyn rupa_core::Dialect, &MySql, &Sqlite] {
        let plain = render(&by_email(ColumnRef::new("email"), "a"), dialect).expect("renders");
        let tabled = render(
            &by_email(ColumnRef::new("email").in_table(USERS), "a"),
            dialect,
        )
        .expect("renders");

        assert_eq!(plain, tabled);
    }
}

#[test]
fn a_recorded_table_shares_the_render_cache_entry() {
    let cache = RenderCache::new(8);
    let plain = cache
        .render(&by_email(ColumnRef::new("email"), "a"), &Postgres)
        .expect("renders");
    let tabled = cache
        .render(
            &by_email(ColumnRef::new("email").in_table(USERS), "b"),
            &Postgres,
        )
        .expect("renders");
    let stats = cache.stats();

    assert!(Arc::ptr_eq(&plain.sql, &tabled.sql), "one shared text");
    assert_eq!((stats.hits, stats.misses), (1, 1));
    assert_eq!(tabled.params, [Value::Text("b".into())]);
}

/// The shape leaves the recorded table out, so a column of another table
/// would hit the entry of its same-named twin: it is refused before the
/// cache is consulted, on a cached shape too.
#[test]
fn a_column_of_another_table_is_refused_even_when_its_shape_is_cached() {
    let accounts = TableRef::with_schema("other", "accounts");
    let cache = RenderCache::new(8);
    let own = cache.render(
        &by_email(ColumnRef::new("email").in_table(USERS), "a"),
        &Postgres,
    );
    let elsewhere = cache.render(
        &by_email(ColumnRef::new("email").in_table(accounts), "c"),
        &Postgres,
    );
    let stats = cache.stats();

    assert!(own.is_ok());
    assert!(
        matches!(&elsewhere, Err(RenderError::Source(error)) if **error == SourceError::ForeignColumn {
            column: "email",
            table: accounts,
            row_source: SourceId(0),
            sources: Box::new([USERS]),
        }),
        "{elsewhere:?}"
    );
    assert_eq!((stats.hits, stats.misses, stats.bypassed), (0, 1, 0));
}
