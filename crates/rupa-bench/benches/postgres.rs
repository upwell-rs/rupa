//! Round trips to a real Postgres: the server `compose.yaml` starts
//! (`podman-compose up -d`, port 15432), or the one `RUPA_BENCH_POSTGRES_URL`
//! names. Either way the benchmark drops and recreates a `users` table, so
//! never point it at a database you use. Skipped, with a note on stderr, when
//! neither is there; a server that is still starting is waited for.
//!
//! ```text
//! podman-compose up -d
//! cargo bench -p rupa-bench --bench postgres
//! ```
//!
//! `executor` vs `raw_client` is rupa's overhead over tokio-postgres (the
//! raw client prepares once, like rupa's statement cache); `repo_database`
//! adds the repository, type erasure and the pool.

use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use rupa::asynchronous::Pool as _;
use rupa::prelude::*;
use rupa::{Database, DbConfig};
use rupa_bench::servers::{Server, exit_with};
use rupa_bench::{POSTGRES_DDL, User, Users, UsersRepo, new_users};
use rupa_driver_tokio_postgres::PgPool;

fn postgres(c: &mut Criterion) {
    let url = match Server::Postgres.ready_url_or_skip("the Postgres benchmarks") {
        Ok(Some(url)) => url,
        Ok(None) => return,
        Err(e) => exit_with(&e),
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let pool = rt.block_on(async {
        let pool = PgPool::connect(&DbConfig::new(&url).max_connections(4))
            .await
            .expect("connect");
        let conn = pool.get().await.unwrap();
        conn.client().batch_execute(POSTGRES_DDL).await.unwrap();
        insert::<User>()
            .values(&new_users(1_000))
            .affected()
            .execute(&conn)
            .await
            .unwrap();
        pool
    });

    let mut g = c.benchmark_group("postgres");
    let conn = rt.block_on(pool.get()).unwrap();
    g.bench_function("get_by_id/executor", |b| {
        b.iter(|| {
            rt.block_on(get::<User>(&42).execute(&conn))
                .unwrap()
                .unwrap()
        })
    });
    let raw = rt
        .block_on(
            conn.client()
                .prepare("SELECT id, email, name, active, prefs FROM users WHERE id = $1"),
        )
        .unwrap();
    g.bench_function("get_by_id/raw_client", |b| {
        b.iter(|| {
            rt.block_on(conn.client().query_one(&raw, &[&42i64]))
                .unwrap()
        })
    });
    drop(conn);

    let users: Arc<dyn Users> = Arc::new(UsersRepo::new(Database::new(pool)));
    g.bench_function("get_by_id/repo_database", |b| {
        b.iter(|| rt.block_on(users.by_id(42)).unwrap().unwrap())
    });
    g.finish();
}

criterion_group!(benches, postgres);
criterion_main!(benches);
