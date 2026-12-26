//! Raw SQL holding names and text made at run time: how it renders on each
//! dialect, and that no cache keeps it.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use fixtures::User;
use rupa_core::dialect::{MySql, Postgres, Sqlite};
use rupa_core::ir::{
    BinOp, DslCall, DslFnDef, ExprNode, RawPart, RawSql, Statement, Subquery, SubqueryKind,
};
use rupa_core::{Dialect, DslError, ExprOps as _, Query, Value, raw, select};
use rupa_sql::{CachedSql, Keep, RenderCache, RenderError, prepare, render};

const DIALECTS: [&dyn Dialect; 3] = [&Postgres, &MySql, &Sqlite];

/// `SELECT id FROM <table>`, the table named at run time.
fn ids_of(table: String) -> Query<Vec<i64>> {
    raw().sql("SELECT id FROM ").ident(table).rows()
}

/// `SELECT 1 WHERE <text>`, the condition made at run time.
fn one_where(text: String) -> Statement {
    raw()
        .sql("SELECT 1 WHERE ")
        .sql_unchecked(text)
        .affected()
        .into_statement()
}

/// Users whose id is in a table named at run time.
fn nested(table: String) -> Statement {
    select::<User>()
        .filter(User::ID.in_(ids_of(table)))
        .all()
        .into_statement()
}

fn keep(_: &dyn Dialect, mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    Ok(args.pop().expect("one argument"))
}

/// `EXISTS (SELECT 1 FROM "made at run time")`, whatever the arguments.
fn run_time_exists(_: &dyn Dialect, _: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    let query = Statement::Raw(RawSql {
        parts: vec![
            RawPart::Sql("SELECT 1 FROM "),
            RawPart::Ident(String::from("made at run time").into()),
        ],
    });

    Ok(ExprNode::Subquery(Box::new(Subquery::new(
        SubqueryKind::Exists,
        query,
    ))))
}

static KEEP: DslFnDef = DslFnDef::new("keep", keep);
static RUN_TIME_EXISTS: DslFnDef = DslFnDef::new("run_time_exists", run_time_exists);

/// `statement`, a filtered select, with a call of `def` added to its filter.
fn beside_dsl(statement: Statement, def: &'static DslFnDef) -> Statement {
    let Statement::Select(mut select) = statement else {
        panic!("expected a select, got {statement:?}");
    };
    let filter = select.filter.take().expect("a filter");
    let call = ExprNode::Dsl(DslCall {
        def,
        args: vec![ExprNode::Value(Value::Bool(true))],
    });

    select.filter = Some(ExprNode::Binary(
        BinOp::And,
        Box::new(filter),
        Box::new(call),
    ));

    Statement::Select(select)
}

/// Renders through `cache`, checking the result against the uncached renderer.
fn cached(cache: &RenderCache, statement: &Statement, dialect: &dyn Dialect) -> CachedSql {
    let cached = cache.render(statement, dialect).expect("cached render");
    let plain = render(statement, dialect).expect("render");

    assert_eq!(*cached.sql, *plain.sql);
    assert_eq!(cached.params, plain.params);

    cached
}

#[test]
fn a_run_time_name_is_quoted_for_the_dialect() {
    let hostile = r#"a"b`c'; DROP TABLE users; --"#;
    let statement = ids_of(hostile.to_owned()).into_statement();

    let [postgres, mysql, sqlite] =
        DIALECTS.map(|dialect| render(&statement, dialect).expect("renders").sql);

    assert_eq!(
        postgres,
        r#"SELECT id FROM "a""b`c'; DROP TABLE users; --""#
    );
    assert_eq!(mysql, r#"SELECT id FROM `a"b``c'; DROP TABLE users; --`"#);
    assert_eq!(sqlite, mysql);
}

#[test]
fn a_dot_is_part_of_a_run_time_name() {
    let qualified = raw()
        .sql("DELETE FROM ")
        .ident("tenant")
        .sql(".")
        .ident("a.b")
        .affected()
        .into_statement();

    let rendered = render(&qualified, &Postgres).expect("renders");

    assert_eq!(rendered.sql, r#"DELETE FROM "tenant"."a.b""#);
}

#[test]
fn an_empty_name_and_one_with_nul_are_refused() {
    let cache = RenderCache::new(64);

    for dialect in DIALECTS {
        for name in ["", "\0", "users\0x"] {
            let plain = ids_of(name.to_owned()).into_statement();

            for statement in [plain, nested(name.to_owned())] {
                let errors = [
                    render(&statement, dialect).expect_err("refused"),
                    cache.render(&statement, dialect).expect_err("refused"),
                    prepare(&statement, dialect).expect_err("refused"),
                ];

                for error in errors {
                    assert!(
                        matches!(&error, RenderError::InvalidIdentifier(refused) if refused == name),
                        "{error:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn values_around_run_time_text_keep_their_order() {
    let statement = raw()
        .sql("SELECT 1 WHERE 1 = ")
        .bind(1i64)
        .sql(" AND ")
        .ident(String::from("b"))
        .sql(" = ")
        .bind(2i64)
        .sql_unchecked(String::from(" OR c IS NULL AND d = "))
        .bind(3i64)
        .affected()
        .into_statement();
    let cache = RenderCache::new(64);

    let [postgres, mysql, sqlite] = DIALECTS.map(|dialect| cached(&cache, &statement, dialect));

    assert_eq!(
        &*postgres.sql,
        r#"SELECT 1 WHERE 1 = $1 AND "b" = $2 OR c IS NULL AND d = $3"#
    );
    assert_eq!(
        &*mysql.sql,
        "SELECT 1 WHERE 1 = ? AND `b` = ? OR c IS NULL AND d = ?"
    );
    assert_eq!(sqlite.sql, mysql.sql);

    for rendered in [postgres, mysql, sqlite] {
        assert_eq!(
            rendered.params,
            [Value::I64(1), Value::I64(2), Value::I64(3)]
        );
    }
}

#[test]
fn run_time_text_is_never_cached() {
    type Case = (&'static str, fn(String) -> Statement);

    let cases: [Case; 5] = [
        ("a name", |text| ids_of(text).into_statement()),
        ("text", one_where),
        ("in a subquery", nested),
        ("in a subquery beside a DSL call", |text| {
            beside_dsl(nested(text), &KEEP)
        }),
        ("made by a DSL call", |text| {
            let users = select::<User>().filter(User::EMAIL.eq(text));

            beside_dsl(users.all().into_statement(), &RUN_TIME_EXISTS)
        }),
    ];

    for (case, statement) in cases {
        for dialect in DIALECTS {
            let cache = RenderCache::new(1024);
            let fixed = select::<User>().all().into_statement();

            cached(&cache, &fixed, dialect);

            let before = cache.stats();

            for n in 0..100 {
                let rendered = cached(&cache, &statement(format!("t{n}")), dialect);

                assert_eq!(rendered.keep, Keep::Once, "{case}");
            }

            let after = cache.stats();

            assert_eq!(after.entries, before.entries, "{case}");
            assert_eq!(after.bypassed, before.bypassed + 100, "{case}");
            assert_eq!((after.hits, after.misses), (0, 1), "{case}");
        }
    }
}

#[test]
fn run_time_text_is_not_kept_with_the_cache_off() {
    let cache = RenderCache::new(0);
    let fixed = select::<User>().all().into_statement();
    let run_time = beside_dsl(nested("t".to_owned()), &KEEP);

    assert_eq!(cached(&cache, &fixed, &Postgres).keep, Keep::Cached);
    assert_eq!(cached(&cache, &run_time, &Postgres).keep, Keep::Once);
}

#[test]
fn static_raw_sql_is_still_cached() {
    let cache = RenderCache::new(64);
    let statement = |id: i64| {
        raw()
            .sql("DELETE FROM users WHERE id = ")
            .bind(id)
            .affected()
            .into_statement()
    };

    let first = cached(&cache, &statement(1), &Postgres);
    let second = cached(&cache, &statement(2), &Postgres);
    let stats = cache.stats();

    assert_eq!([first.keep, second.keep], [Keep::Cached; 2]);
    assert_eq!(second.params, [Value::I64(2)]);
    assert_eq!((stats.hits, stats.misses, stats.bypassed), (1, 1, 0));
    assert_eq!(stats.entries, 1);
}

#[test]
fn only_text_fixed_at_compile_time_is_reported() {
    let cache = RenderCache::new(64);
    let fixed = raw()
        .sql("SELECT 1 WHERE id = ")
        .bind(1i64)
        .affected()
        .into_statement();
    let run_time = raw()
        .sql("SELECT 1 FROM ")
        .ident(String::from("b"))
        .sql(" WHERE id = ")
        .bind(1i64)
        .affected()
        .into_statement();
    let fixed_rendered = cached(&cache, &fixed, &Postgres);
    let run_time_rendered = cached(&cache, &run_time, &Postgres);

    assert_eq!(fixed_rendered.reported(), Some("SELECT 1 WHERE id = $1"));
    assert_eq!(run_time_rendered.reported(), None);
}

#[test]
fn prepared_text_is_reported_only_when_fixed_at_compile_time() {
    let fixed = raw()
        .sql("SELECT 1 WHERE id = ")
        .bind(1i64)
        .affected()
        .into_statement();
    let run_time = [
        ids_of("b".to_owned()).into_statement(),
        one_where("id = 1".to_owned()),
        nested("t".to_owned()),
    ];

    let reported = prepare(&fixed, &Postgres).expect("renders");

    assert_eq!(reported.reported(), Some("SELECT 1 WHERE id = $1"));

    for statement in run_time {
        let prepared = prepare(&statement, &Postgres).expect("renders");

        assert_eq!(prepared.reported(), None, "{}", prepared.sql());
    }
}
