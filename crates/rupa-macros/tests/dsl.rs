//! User-defined `#[dsl::function]`s and built-ins, through `#[query]` and
//! `#[repository]`, on the memory backend.

use std::sync::Arc;

use rupa::dsl::{self, Dialect, DialectId, DslError, Expr, Text, Value};
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    theme: String,
    beta: bool,
}

/// A user with text and JSON for the DSL functions.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users", insert)]
pub struct User {
    #[id]
    id: i64,
    email: String,
    #[column(json)]
    prefs: Prefs,
}

/// A user-defined function: available everywhere (standard SQL), with an
/// `eval` so the memory backend can run it.
#[dsl::function(eval = eval_longer_than)]
pub fn longer_than(s: Expr<String>, n: Expr<i64>) -> Expr<bool> {
    Expr::raw_op(">", Expr::<i64>::call("char_length", [s]), n)
}

fn eval_longer_than(args: &[Value]) -> Result<Value, DslError> {
    match args {
        [Value::Text(s), Value::I64(n)] => Ok(Value::Bool(s.chars().count() as i64 > *n)),
        _ => Ok(Value::Null(rupa::SqlType::Bool)),
    }
}

/// A user-defined function giving back the text type it is given: its type
/// parameter types the builder, and its one lowering runs at the default.
#[dsl::function(eval = eval_reversed)]
pub fn reversed<T: Text = String>(dialect: &dyn Dialect, s: Expr<T>) -> Result<Expr<T>, DslError>
where
    Expr<T>: Clone,
{
    match dialect.id() {
        DialectId::Postgres | DialectId::MySql => Ok(Expr::call("reverse", [s])),
        other => Err(DslError::unsupported("reversed", other)),
    }
}

fn eval_reversed(args: &[Value]) -> Result<Value, DslError> {
    match args {
        [Value::Text(s)] => Ok(Value::Text(s.chars().rev().collect())),
        _ => Ok(Value::Null(rupa::SqlType::Text)),
    }
}

/// A user-defined function with a constant argument: its lowering reads the
/// suffix, which it couldn't with a bound value, and makes a pattern of it.
#[dsl::function(eval = eval_ends_with)]
pub fn ends_with(s: Expr<String>, suffix: &str) -> Expr<bool> {
    Expr::raw_op("LIKE", s, Expr::<String>::constant(format!("%{suffix}")))
}

fn eval_ends_with(args: &[Value]) -> Result<Value, DslError> {
    match args {
        [Value::Text(s), Value::Text(suffix)] => Ok(Value::Bool(s.ends_with(suffix.as_str()))),
        _ => Ok(Value::Null(rupa::SqlType::Bool)),
    }
}

/// A statement built once that only some dialects render.
#[repository]
pub trait Reversed: Send + Sync {
    #[query(filter = reversed(email) == $reversed, order_by = id)]
    async fn by_reversed(&self, reversed: &str) -> Result<Vec<User>, rupa::DatabaseError>;
}

#[repository]
pub trait Users: Send + Sync {
    #[query(filter = dsl::ilike(email, $pattern) && longer_than(email, $n), order_by = id)]
    async fn search(&self, pattern: &str, n: i64) -> Result<Vec<User>, rupa::DatabaseError>;

    /// Statically gated (`JsonContainment`); the memory dialect has it.
    #[query(filter = dsl::json_contains(prefs, $part), order_by = id)]
    async fn with_prefs(&self, part: serde_json::Value) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(filter = dsl::lower(email) == $email)]
    async fn by_email_ci(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;

    #[query(filter = ends_with(email, ".io"), order_by = id)]
    async fn dot_io(&self) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(filter = ends_with(email, $suffix), order_by = id)]
    async fn by_suffix(&self, suffix: &str) -> Result<Vec<User>, rupa::DatabaseError>;
}

fn db() -> MemoryDb {
    let mut db = MemoryDb::new();
    db.register::<User>();
    let users = [
        (1, "Ada@Example.com", "dark", true),
        (2, "bob@x.io", "light", false),
        (3, "ADAM@example.org", "dark", false),
    ]
    .map(|(id, email, theme, beta)| User {
        id,
        email: email.into(),
        prefs: Prefs {
            theme: theme.into(),
            beta,
        },
    });
    insert::<User>()
        .values(&users)
        .affected()
        .execute(&db)
        .unwrap();
    db
}

#[test]
fn dsl_functions_in_a_repository() {
    let repo: Arc<dyn Users> = Arc::new(UsersRepo::new(db()));
    let ids = |v: Vec<User>| v.into_iter().map(|u| u.id).collect::<Vec<_>>();

    let found = pollster::block_on(repo.search("ada%", 15)).unwrap();
    assert_eq!(
        ids(found),
        [3],
        "both match ILIKE, only one is longer than 15"
    );
    assert_eq!(
        ids(pollster::block_on(repo.with_prefs(serde_json::json!({"theme": "dark"}))).unwrap()),
        [1, 3]
    );
    assert_eq!(
        ids(pollster::block_on(repo.with_prefs(serde_json::json!({"beta": true}))).unwrap()),
        [1]
    );
    let bob = pollster::block_on(repo.by_email_ci("bob@x.io")).unwrap();
    assert_eq!(bob.map(|u| u.id), Some(2));
}

#[test]
fn dsl_functions_render_for_postgres() {
    #[query(filter = dsl::ilike(email, $pattern) && longer_than(email, $n))]
    fn search(pattern: &str, n: i64) -> Vec<User>;

    let r = rupa::sql::render_query(&search("ada%", 3), &rupa::Postgres).unwrap();
    assert_eq!(
        r.sql,
        r#"SELECT "id", "email", "prefs" FROM "users" WHERE "email" ILIKE $1 AND char_length("email") > $2"#
    );
}

#[test]
fn constant_arguments_reach_the_lowering() {
    let repo = UsersRepo::new(db());
    let ids = |v: Vec<User>| v.into_iter().map(|u| u.id).collect::<Vec<_>>();
    let rendered = rupa::sql::render_query(
        &select::<User>()
            .filter(ends_with(User::EMAIL, ".org"))
            .all(),
        &rupa::Postgres,
    )
    .expect("renders");

    assert_eq!(ids(pollster::block_on(repo.dot_io()).unwrap()), [2]);
    assert_eq!(
        ids(pollster::block_on(repo.by_suffix(".org")).unwrap()),
        [3]
    );
    assert_eq!(
        rendered.sql,
        r#"SELECT "id", "email", "prefs" FROM "users" WHERE "email" LIKE $1"#
    );
    assert_eq!(rendered.params, [Value::Text("%.org".into())]);
}

/// A generic function's call over bounded text is typed by its input, and
/// lowers through the same definition as one over unbounded text.
#[test]
fn generic_functions_type_their_result_by_their_input() {
    let bounded: Expr<rupa::VarChar<8>, User> = reversed(
        Expr::<rupa::VarChar<8>, User>::from_node(User::EMAIL.into_node()),
    );
    let unbounded: Expr<String, User> = reversed(User::EMAIL);

    let render = |e: Expr<bool, User>| {
        rupa::sql::render_query(
            &select::<User>().filter(e).build::<Vec<User>>(),
            &rupa::Postgres,
        )
        .expect("renders")
        .sql
    };

    assert_eq!(
        render(bounded.eq("x")),
        r#"SELECT "id", "email", "prefs" FROM "users" WHERE reverse("email") = $1"#
    );
    assert_eq!(
        render(unbounded.eq("x")),
        render(reversed(User::EMAIL).eq("x"))
    );
    assert!(
        rupa::sql::render_query(
            &select::<User>()
                .filter(reversed(User::EMAIL).eq("x"))
                .build::<Vec<User>>(),
            &rupa::Sqlite
        )
        .is_err()
    );
}

/// A function call reads what its arguments read: over a join's source
/// handles it fits the join's condition, over the entity's own columns its
/// filter.
#[test]
fn function_calls_take_the_scope_of_their_arguments() {
    let joined = select::<User>()
        .inner_join_on::<User>(|(a, b)| reversed(a.col(User::EMAIL)).eq(b.col(User::EMAIL)))
        .filter(|(a, _)| longer_than(a.col(User::EMAIL), 3))
        .all();
    let single = select::<User>()
        .filter(longer_than(reversed(User::EMAIL), 3))
        .all();
    let joined = rupa::sql::render_query(&joined, &rupa::Postgres).expect("renders");
    let single = rupa::sql::render_query(&single, &rupa::Postgres).expect("renders");

    assert!(
        joined.sql.ends_with(
            r#"ON reverse("t0"."email") = "t1"."email" WHERE char_length("t0"."email") > $1"#
        ),
        "{}",
        joined.sql
    );
    assert_eq!(
        single.sql,
        r#"SELECT "id", "email", "prefs" FROM "users" WHERE char_length(reverse("email")) > $1"#
    );
}

/// Runtime-checked functions work with a dialect chosen at run time;
/// statically gated ones would not compile here (see `ui/dsl_static_gate_on_dyn_dialect.rs`).
#[test]
fn runtime_checked_functions_work_with_a_dynamic_dialect() {
    #[repository]
    pub trait Search: Send + Sync {
        #[query(filter = dsl::ilike(email, $pattern), order_by = id)]
        async fn search(&self, pattern: &str) -> Result<Vec<User>, rupa::DatabaseError>;
    }
    let boxed = rupa::asynchronous::BoxExecutor::new(db().into_async());
    let repo: Arc<dyn Search> = Arc::new(SearchRepo::new(boxed));
    let found = pollster::block_on(repo.search("%EXAMPLE%")).unwrap();
    assert_eq!(found.iter().map(|u| u.id).collect::<Vec<_>>(), [1, 3]);
}

#[test]
fn a_statement_built_once_runs_its_dsl_call_with_each_value() {
    let repo: Arc<dyn Reversed> = Arc::new(ReversedRepo::new(db()));

    let found = pollster::block_on(repo.by_reversed("oi.x@bob")).expect("runs");
    let none = pollster::block_on(repo.by_reversed("bob@x.io")).expect("runs");

    assert_eq!(found.iter().map(|user| user.id).collect::<Vec<_>>(), [2]);
    assert!(none.is_empty());
}

#[test]
fn verify_renders_for_the_dialects_named() {
    rupa::verify!(Reversed; dialects = [rupa::Postgres, rupa::MySql]);
}

#[test]
#[should_panic(expected = "Reversed::by_reversed on sqlite")]
fn verify_names_each_statement_a_dialect_cant_render() {
    rupa::verify!(Reversed);
}
