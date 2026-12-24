//! The conformance suite against a real Postgres in Docker: on one executor,
//! then through the registry's pooled `Database`.

mod common;

use std::time::Duration;

use std::error::Error as StdError;
use std::fmt::Debug;

use common::PgServer;
use rupa::Execute as _;
use rupa::asynchronous::Pool;
use rupa::asynchronous::{Transactional, TxConnection};
use rupa::core::ScalarColumn;
use rupa::prelude::*;
use rupa::{DbConfig, PoolConfig, Registry, raw};
use rupa_conformance::composite_fixture::{Pin, Point, SwappedPoint};
use rupa_conformance::{Harness, POSTGRES_DDL};
use rupa_driver_sqlx::postgres::{FieldReadError, PgDriver, PgExecutor, PgPool, WriteError};
use rupa_driver_sqlx::{Backend, SqlxError};

struct Pg(PgExecutor);

impl Harness for Pg {
    type Exec = PgExecutor;

    async fn reset(&mut self) {
        self.0.script(POSTGRES_DDL).await.expect("reset schema");
    }

    fn exec(&mut self) -> &mut PgExecutor {
        &mut self.0
    }
}

#[tokio::test]
async fn conformance() {
    let server = PgServer::start().await;
    let url = server.url.as_str();
    let mut h = Pg(server.connect().await);
    rupa_conformance::run(&mut h).await;
    rupa_conformance::run_transactions(&mut h).await;

    let other = server.connect().await;
    rupa_conformance::run_locks(&h.0, &other).await;
    h.reset().await;
    rupa_conformance::loads_read_one_snapshot(&h.0, &other).await;
    rupa_conformance::lock_waits(&h.0, &other, || {
        tokio::time::sleep(std::time::Duration::from_millis(200))
    })
    .await;
    h.reset().await;
    rupa_conformance::concurrent_read_then_write(&h.0, &other, || {
        tokio::time::sleep(std::time::Duration::from_millis(200))
    })
    .await;

    let victim = server.connect().await;
    rupa_conformance::cancelled_lock(&h.0, victim).await;

    let victim = server.connect().await;
    rupa_conformance::cancelled_unlock(victim).await;
    rupa_conformance::cancelled_tx_control(async || server.connect().await).await;
    h.reset().await;
    rupa_conformance::concurrent_owed_rollback(&h.0).await;
    observed(&server, &mut h).await;
    dropped_tx_marks_the_connection_dirty(&mut h.0).await;
    h.reset().await;
    composite_fields_by_their_types(&mut h.0).await;

    let pool = PgPool::connect(&DbConfig::new(url).max_connections(1))
        .await
        .expect("pool");
    rupa_conformance::dropped_pooled_lock(&pool, &other).await;
    rupa_conformance::dropped_pooled_tx_lock(&pool, &other).await;
    rupa_conformance::contended_pooled_try(&pool, &other).await;
    rupa_conformance::cancelled_pooled_begin(&pool).await;
    rupa_conformance::cancelled_pooled_row_lock(&pool, &other).await;

    // Again through the registry: a deadpool pool behind a type-erased
    // `Database`, selected by name since `postgres:` URLs have other drivers.
    let config: DbConfig = serde_json::from_value(serde_json::json!({
        "url": url,
        "driver": "sqlx-postgres",
        "application_name": "rupa-sqlx-test",
        "pool": { "max_size": 3 },
    }))
    .unwrap();
    let db = Registry::new()
        .with(PgDriver::new())
        .connect(&config)
        .await
        .expect("pool");
    rupa_conformance::run_database(&db, POSTGRES_DDL).await;
    pooled_connections(url).await;
}

/// What the executor reports, and nothing of a migration run on a database of
/// its own.
async fn observed(server: &PgServer, h: &mut Pg) {
    h.reset().await;
    let slow = server
        .connect()
        .await
        .with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed(&h.0, &slow).await;

    h.0.script("CREATE DATABASE observed_migration")
        .await
        .expect("create a database");
    let (server_url, _) = server.url.rsplit_once('/').expect("a database name");
    let mut session = PgExecutor::connect(&format!("{server_url}/observed_migration"))
        .await
        .expect("connect");
    rupa_conformance::run_observed_migration(&mut session).await;
}

/// The async-drop strategy, observed directly: a dropped `PgTx` leaves the
/// executor dirty until the rollback is sent.
async fn dropped_tx_marks_the_connection_dirty(exec: &mut PgExecutor) {
    exec.script(POSTGRES_DDL).await.unwrap();
    assert!(!exec.is_dirty());
    drop(exec.begin().await.unwrap());
    assert!(
        exec.is_dirty(),
        "drop cannot await, so the rollback is owed"
    );
    exec.clean().await.unwrap();
    assert!(!exec.is_dirty());
    // The server agrees: no transaction is open, so SAVEPOINT is refused.
    assert!(exec.script("SAVEPOINT probe").await.is_err());
}

/// Dirty connections are cleaned on return; options reach each connection.
async fn pooled_connections(url: &str) {
    use rupa::ExprOps as _;
    use rupa_conformance::Note;

    let pool = PgPool::connect(&DbConfig::new(url).pool(PoolConfig::default().max_size(1)))
        .await
        .unwrap();
    {
        let conn = pool.get().await.unwrap();
        drop(conn.begin().await.unwrap());
        assert!(conn.is_dirty());
    }
    let conn = pool.get().await.unwrap();
    assert!(!conn.is_dirty(), "recycling cleaned it");
    assert!(
        conn.script("SAVEPOINT probe").await.is_err(),
        "no transaction is open on the reused connection"
    );
    drop(conn);

    // `statement_cache_size` bounds each connection's prepared statements.
    let config: DbConfig =
        serde_json::from_value(serde_json::json!({ "url": url, "statement_cache_size": 2 }))
            .unwrap();
    let small = PgPool::connect(&config).await.unwrap();
    let mut conn = small.get().await.unwrap();
    conn.script(POSTGRES_DDL).await.unwrap();
    for n in 1..=4i64 {
        let ids: Vec<i64> = (0..n).collect();
        let q = rupa::core::select::<Note>().filter(Note::ID.in_(ids)).all();
        q.execute(&conn).await.unwrap();
    }

    assert_eq!(conn.cached_statements(), 2, "least recently used dropped");

    // A wrong password fails at connect, with the server's error.
    let bad = url.replace("postgres:postgres@", "postgres:wrong@");
    let err = PgPool::connect(&DbConfig::new(bad)).await.unwrap_err();
    assert!(err.to_string().contains("password"), "{err}");
}

/// The composite types of [`composite_fields_by_their_types`], in the
/// schema the conformance reset keeps.
const COMPOSITE_TYPES: &str = r#"DO $types$
BEGIN
    CREATE TYPE "Composite Types".documents AS (plain json, packed jsonb);
    CREATE TYPE "Composite Types".mixed AS (count integer, label text);
EXCEPTION
    WHEN duplicate_object THEN NULL;
END
$types$"#;

/// A field of `json` and one of `jsonb`.
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(schema = "Composite Types", name = "documents")]
struct Documents {
    plain: Option<Json<serde_json::Value>>,
    packed: Option<Json<serde_json::Value>>,
}

/// The type `mixed`, with its fields' types swapped: text for its integer,
/// an integer for its text.
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(schema = "Composite Types", name = "mixed")]
struct Mixed {
    count: Option<String>,
    label: Option<i32>,
}

/// A composite type the database lacks.
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(schema = "Composite Types", name = "absent")]
struct Absent {
    a: Option<i32>,
}

/// The `T`s among `error` and its sources.
fn sources<'e, T: StdError + 'static>(
    error: &'e (dyn StdError + 'static),
) -> impl Iterator<Item = &'e T> {
    std::iter::successors(Some(error), |e| (*e).source()).filter_map(|e| e.downcast_ref::<T>())
}

/// `value` selected back as a `T`.
async fn echo<T: ScalarColumn + FromRow + Debug + Send + 'static>(
    exec: &PgExecutor,
    value: T,
) -> Result<Vec<T>, SqlxError> {
    raw()
        .sql("SELECT ")
        .bind(value)
        .rows::<Vec<T>>()
        .execute(exec)
        .await
}

/// sqlx writes and reads a composite's fields by their types in the
/// database, `json` and `jsonb` among them, and refuses a value of another
/// type than its field's, or of a type the database lacks, before anything
/// is sent. A record in the text format, whose fields sqlx gives without
/// their types, is an error rather than a panic.
async fn composite_fields_by_their_types(exec: &mut PgExecutor) {
    exec.script(COMPOSITE_TYPES).await.expect("composite types");

    let documents = Documents {
        plain: Some(Json(serde_json::json!({"a": [1, 2]}))),
        packed: Some(Json(serde_json::json!({"b": null}))),
    };
    let echoed = echo(exec, documents.clone())
        .await
        .expect("json and jsonb fields round trip");
    let text = sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"SELECT ROW('{"a": [1, 2]}'::json, '{"b": null}'::jsonb)::"Composite Types".documents"#,
    ))
    .fetch_one(exec.connection())
    .await
    .expect("a row in the text format");
    let from_text = <sqlx::Postgres as Backend>::read(&text, 0, Documents::SQL_TYPE)
        .expect_err("a record in the text format is refused");
    let absent = echo(exec, Absent { a: Some(1) })
        .await
        .expect_err("a type the database lacks is refused");
    let text_for_integer = echo(
        exec,
        Mixed {
            count: Some("1".to_owned()),
            label: None,
        },
    )
    .await;
    let swapped = echo(
        exec,
        SwappedPoint {
            y: Some(2),
            x: Some(1),
        },
    )
    .await;
    let nested = echo(
        exec,
        Pin {
            at: Some(Point::at(1, 2)),
        },
    )
    .await;
    let integer_for_text = echo(
        exec,
        Mixed {
            count: None,
            label: Some(1),
        },
    )
    .await;

    assert_eq!(echoed, std::slice::from_ref(&documents));
    assert!(
        sources::<FieldReadError>(&from_text).any(|e| matches!(e, FieldReadError::TextFormat)),
        "{from_text:?}"
    );
    assert!(
        sources::<WriteError>(&absent)
            .any(|e| matches!(e, WriteError::Missing(ty) if *ty == Absent::TYPE.composite_name())),
        "{absent:?}"
    );

    for (case, written) in [("swapped", swapped.map(drop)), ("nested", nested.map(drop))] {
        assert!(
            matches!(written, Err(SqlxError::Fields(_))),
            "{case}: a field mismatch is a variant of its own: {written:?}"
        );
    }

    for refused in [text_for_integer, integer_for_text] {
        let refused = refused.expect_err("a value of another type is refused");

        assert!(
            sources::<WriteError>(&refused).any(|e| matches!(e, WriteError::Type { .. })),
            "{refused:?}"
        );
    }
}
