//! A tour of what RUPA can do so far (milestones 1–7).
//!
//! Run with: `cargo run -p rupa --example tour`
//!
//! - Entities with their capabilities; typed insert and patch structs.
//! - Queries built with the typed builder: plain values, no IO.
//! - The same query rendered to Postgres SQL with bound parameters...
//! - ...and executed by the in-memory backend, which never sees SQL.
//! - A DSL function: lowered to SQL for Postgres, evaluated in memory.
//! - Transactions: closure and guard APIs, nested savepoints.
//! - An executor chosen at run time (`asynchronous::BoxExecutor`).
//! - A repository trait shared as `Arc<dyn Trait>`, the way DI holds it.

use chrono::{DateTime, Utc};
use rupa::prelude::*;
use rupa::{Dialect, DialectId, DslError, Postgres, Value};
use rupa_driver_memory::MemoryDb;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Prefs {
    theme: String,
    beta: bool,
}

/// Each entity capability is opted into: rows can be fetched by id, inserted
/// and deleted. Writes go through the shapes below; `Updatable` on the
/// entity itself also lets a whole row be written back by id. `prefs` is a JSON
/// column of any type that is `Serialize + Deserialize`; `prefs: Json<Prefs>`
/// makes the same column.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users", schema = "app", get, insert, delete, update)]
struct User {
    #[id(generated)] // the database assigns it; inserts leave it out
    id: i64,
    email: String,
    nickname: Option<String>,
    active: bool,
    #[column(name = "created")]
    created_at: DateTime<Utc>,
    #[column(json)]
    prefs: Prefs,
}

/// Typed insert input: everything a new user needs, and no id.
#[derive(Insertable)]
#[insertable(entity = User)]
struct NewUser {
    email: String,
    nickname: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    prefs: Prefs,
}

/// Partial update: `None` leaves a column alone.
#[derive(Updatable)]
#[updatable(entity = User)]
struct UserPatch {
    #[id]
    id: i64,
    nickname: Option<Option<String>>,
    active: Option<bool>,
}

/// A repository: declared queries, implemented for its own view and owned type. `async` and
/// receivers are the author's choice; this one is dyn-compatible (the
/// default), so it can be shared as `Arc<dyn UserRepository>`.
#[repository]
trait UserRepository: Send + Sync {
    #[query(filter = email == $email)]
    async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;

    /// Built-in DSL functions in the query grammar, resolved by Rust path.
    /// `json_contains` is statically gated: this impl requires a dialect
    /// with `JsonContainment` (Postgres, memory), checked at compile time.
    #[query(filter = rupa::dsl::ilike(email, $pattern) && rupa::dsl::json_contains(prefs, $prefs), order_by = id)]
    async fn search(
        &self,
        pattern: &str,
        prefs: serde_json::Value,
    ) -> Result<Vec<User>, rupa::DatabaseError>;

    /// Every method of an async repository is an `async fn`.
    #[query(filter = active == $active && prefs.theme == $theme, order_by = created_at desc)]
    async fn active_by_theme(
        &self,
        active: bool,
        theme: &str,
    ) -> Result<Vec<User>, rupa::DatabaseError>;
}

/// An entity with no capabilities: `get::<AuditLog>(..)`,
/// `insert::<AuditLog>()` and `delete::<AuditLog>()` would not compile.
#[derive(Debug, Entity)]
#[entity(table = "audit_log")]
#[allow(dead_code)]
struct AuditLog {
    #[id]
    id: i64,
    message: String,
}

fn new_user(email: &str, nickname: Option<&str>, active: bool, theme: &str, hours: i64) -> NewUser {
    NewUser {
        email: email.into(),
        nickname: nickname.map(Into::into),
        active,
        created_at: DateTime::from_timestamp(1_700_000_000 + hours * 3600, 0).unwrap(),
        prefs: Prefs {
            theme: theme.into(),
            beta: hours % 2 == 0,
        },
    }
}

// ---------------------------------------------------------------------------
// A DSL function: case-insensitive equality
// ---------------------------------------------------------------------------

/// Written with `#[dsl::function]`. The body lowers the call per dialect at
/// render time (runtime-checked: other dialects get an error, not bad SQL);
/// the memory backend runs `eval` instead. Arguments are expressions, so the
/// compared value is always a bound parameter.
#[rupa::dsl::function(eval = eval_ci_eq)]
fn ci_eq(dialect: &dyn Dialect, a: Expr<String>, b: Expr<String>) -> Result<Expr<bool>, DslError> {
    match dialect.id() {
        DialectId::Postgres => {
            let (a, b) = (
                Expr::<String>::call("upper", [a]),
                Expr::<String>::call("upper", [b]),
            );
            Ok(Expr::raw_op("=", a, b))
        }
        other => Err(DslError::unsupported("ci_eq", other)),
    }
}

fn eval_ci_eq(args: &[Value]) -> Result<Value, DslError> {
    match args {
        [Value::Text(a), Value::Text(b)] => Ok(Value::Bool(a.eq_ignore_ascii_case(b))),
        _ => Ok(Value::Null(rupa::SqlType::Bool)),
    }
}

// ---------------------------------------------------------------------------

fn show_sql<R>(title: &str, query: &Query<R>) {
    let rendered = rupa::sql::render_query(query, &Postgres).expect("render");
    println!("\n── {title}\n   {}", rendered.sql);
    for (i, p) in rendered.params.iter().enumerate() {
        println!("   ${} = {p:?}", i + 1);
    }
}

fn main() {
    // 1. Build queries. Nothing touches a database here.
    let signup = insert::<User>()
        .values(&new_user("ada@example.com", Some("ada"), true, "dark", 1))
        .returning_one();
    let active_dark = select::<User>()
        .filter(User::ACTIVE.eq(true))
        .filter(User::PREFS.path("theme").text().eq("dark"))
        .order_by(User::CREATED_AT.desc())
        .limit(10)
        .all();
    let by_email = select::<User>()
        .filter(ci_eq(User::EMAIL, "ADA@EXAMPLE.COM"))
        .optional();
    let patch = update::<User>()
        .values(&UserPatch {
            id: 1,
            nickname: Some(None),
            active: None,
        })
        .affected();

    // 2. Render them for Postgres: SQL text plus bound parameters, never interpolated.
    println!("Rendered for Postgres:");
    show_sql(
        "insert from a typed input struct, returning the stored row",
        &signup,
    );
    show_sql("active users with the dark theme", &active_dark);
    // The same query for other dialects: same meaning, dialect-specific SQL
    // (MySQL needs emulated NULL ordering and JSON null handling).
    for (name, dialect) in [
        ("MySQL", &rupa::MySql as &dyn rupa::Dialect),
        ("SQLite", &rupa::Sqlite),
    ] {
        let r = rupa::sql::render_query(&active_dark, dialect).expect("render");
        println!("   {name}: {}", r.sql);
    }

    show_sql(
        "case-insensitive email lookup (DSL function, lowered)",
        &by_email,
    );
    show_sql("partial update: only the patch's `Some` fields", &patch);

    let db = run_in_memory(signup, active_dark, by_email, patch);
    let db = run_boxed(db);
    run_repository(db);
}

/// 5. A repository, held the way a DI container holds components.
fn run_repository(db: MemoryDb) {
    use std::sync::Arc;

    // An async repository runs on the sync database directly: its futures
    // are already complete, so no runtime or adapter is involved.
    let users: Arc<dyn UserRepository> = Arc::new(UserRepositoryRepo::new(db));
    println!(
        "
Repository behind Arc<dyn UserRepository>:"
    );
    let grace = pollster::block_on(users.by_email("grace@example.com")).unwrap();
    println!("   by_email (async) -> {:?}", grace.map(|u| u.id));
    let dark = pollster::block_on(users.active_by_theme(true, "dark")).unwrap();
    println!(
        "   active_by_theme -> {:?}",
        dark.iter().map(|u| &u.email).collect::<Vec<_>>()
    );
    let found = pollster::block_on(users.search("%EXAMPLE.COM", serde_json::json!({"beta": true})))
        .unwrap();
    println!(
        "   search with ilike + json_contains -> {:?}",
        found.iter().map(|u| &u.email).collect::<Vec<_>>()
    );
}

/// 3. Run the very same queries on the in-memory backend (sync executor).
fn run_in_memory(
    signup: Query<User>,
    active_dark: Query<Vec<User>>,
    by_email: Query<Option<User>>,
    patch: Query<u64>,
) -> MemoryDb {
    use rupa_driver_memory::MemoryError;

    println!("\nExecuted on the memory backend:");
    let mut db = MemoryDb::new();
    db.register::<User>();

    let ada = signup.execute(&db).unwrap();
    println!("   inserted {} with generated id {}", ada.email, ada.id);
    let others = [
        new_user("grace@example.com", None, true, "dark", 2),
        new_user("linus@example.com", Some("torvalds"), false, "dark", 3),
        new_user("barbara@example.com", Some("barb"), true, "light", 4),
    ];
    let rest = insert::<User>()
        .values(&others)
        .returning_all()
        .execute(&db)
        .unwrap();
    println!(
        "   inserted {} more, ids {:?}",
        rest.len(),
        rest.iter().map(|u| u.id).collect::<Vec<_>>()
    );

    let found = active_dark.execute(&db).unwrap();
    println!(
        "   active + dark, newest first: {:?}",
        found.iter().map(|u| &u.email).collect::<Vec<_>>()
    );

    let by_ci = by_email.execute(&db).unwrap();
    println!(
        "   ci_eq lookup (evaluated, not lowered): {:?}",
        by_ci.map(|u| u.email)
    );

    patch.execute(&db).unwrap();
    let mut ada = get::<User>(&1).execute(&db).unwrap().expect("ada exists");
    println!("   after the patch, ada's nickname is {:?}", ada.nickname);

    // One model: update the whole entity by its id.
    ada.prefs.theme = "light".into();
    update::<User>()
        .values(&ada)
        .affected()
        .execute(&db)
        .expect("updates ada");
    println!(
        "   full update -> theme is now {:?}",
        get::<User>(&1).execute(&db).unwrap().unwrap().prefs.theme
    );

    // Transactions. The closure form commits on Ok and rolls back on Err;
    // a nested call is a savepoint, so its failure leaves the outer work intact.
    let outcome = db.transaction(|tx| {
        update::<User>()
            .values(&UserPatch {
                id: 2,
                nickname: Some(Some("amazing grace".into())),
                active: None,
            })
            .affected()
            .execute(tx)?;
        let nested: Result<(), MemoryError> = tx.transaction(|inner| {
            delete::<User>().by_id(&1).affected().execute(inner)?;
            Err(MemoryError::Unsupported("changed my mind".into()))
        });
        println!("   nested transaction rolled back: {}", nested.is_err());
        Ok::<_, MemoryError>(())
    });
    outcome.unwrap();
    println!(
        "   after commit: grace is {:?}, ada still exists: {}",
        get::<User>(&2).execute(&db).unwrap().unwrap().nickname,
        get::<User>(&1).execute(&db).unwrap().is_some()
    );

    // The guard form: a dropped `Tx` rolls back.
    {
        let tx = db.begin().unwrap();
        delete::<User>()
            .filter(User::ID.gt(0))
            .affected()
            .execute(&tx)
            .unwrap();
    }
    println!(
        "   dropped tx (deleted everything) -> {} users still there",
        select::<User>().all().execute(&db).unwrap().len()
    );

    let removed = delete::<User>()
        .filter(User::ACTIVE.eq(false))
        .affected()
        .execute(&db)
        .unwrap();
    println!("   deleted {removed} inactive user(s)");

    // Result shapes are checked: `.one()` on several rows is an error, not a silent pick.
    let err = select::<User>().one().execute(&db).unwrap_err();
    println!("   .one() over several rows -> {err}");

    db
}

/// 4. An executor chosen at run time: boxed, dialect known only dynamically.
fn run_boxed(db: MemoryDb) -> MemoryDb {
    use rupa::ExecError;
    use rupa::asynchronous::BoxExecutor;

    let dynamic = BoxExecutor::new(db.clone().into_async());
    println!(
        "\nBoxed async executor, dialect {:?}:",
        dynamic.dialect().id()
    );
    let count = pollster::block_on(select::<User>().all().execute(&dynamic))
        .unwrap()
        .len();
    println!("   {count} user(s) remain");
    let missing = pollster::block_on(
        select::<User>()
            .filter(User::ID.eq(99))
            .one()
            .execute(&dynamic),
    )
    .unwrap_err();
    println!(
        "   missing row -> {:?} (inspectable through any driver)",
        missing.result_error()
    );
    db
}
