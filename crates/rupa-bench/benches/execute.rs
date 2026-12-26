//! Executing queries without a server: the in-memory backend and SQLite
//! (in memory, so no disk IO).
//!
//! The SQLite groups compare the same lookup through each layer an
//! application might use, so the difference between them is that layer's
//! overhead:
//!
//! - `executor`: a `SqliteExecutor`, statically dispatched;
//! - `blocking_executor`: the same executor as an async one (`Blocking`),
//!   so `query.execute` returns a future, polled once;
//! - `repo_shared`: an `Arc<dyn Users>` repository over one shared executor;
//! - `repo_database`: the same repository over a type-erased, pooled
//!   `Database` (what `rupa::connect` returns).

use std::hint::black_box;
use std::sync::Arc;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use rupa::asynchronous::Blocking;
use rupa::prelude::*;
use rupa::sync::Pool as _;
use rupa::{Database, PoolConfig};
use rupa_bench::allocs::ready;
use rupa_bench::allocs::{Lookups, Members as _, MembersRepo};
use rupa_bench::allocs::{ids as member_ids, seeded_pool as seeded_members};
use rupa_bench::{NewUser, SQLITE_DDL, User, Users, UsersRepo, new_users};
use rupa_driver_memory::MemoryDb;
use rupa_driver_rusqlite::{SqliteExecutor, SqliteManager, SqlitePool, SqliteTarget};

const ROWS: usize = 1_000;

fn seeded_sqlite() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().unwrap();
    seed(&mut exec);
    exec
}

fn seed(exec: &mut SqliteExecutor) {
    exec.connection().execute_batch(SQLITE_DDL).unwrap();
    let users = new_users(ROWS);
    for chunk in users.chunks(100) {
        insert::<User>()
            .values(chunk)
            .affected()
            .execute(exec)
            .unwrap();
    }
}

fn seeded_pool() -> SqlitePool {
    let manager = SqliteManager::new(SqliteTarget::Memory);
    let pool = SqlitePool::new(manager, &PoolConfig::default()).unwrap();
    seed(&mut pool.get().unwrap());
    pool
}

/// Ids spread over the table, so lookups don't hit one hot row.
fn ids() -> impl FnMut() -> i64 {
    let mut i = 0;
    move || {
        i = (i + 7919) % ROWS as i64;
        i + 1
    }
}

fn sqlite(c: &mut Criterion) {
    let mut g = c.benchmark_group("sqlite");

    let exec = seeded_sqlite();
    let mut next = ids();
    g.bench_function("get_by_id/executor", |b| {
        b.iter(|| get::<User>(&next()).execute(&exec).unwrap().unwrap())
    });
    g.bench_function("active_page_50/executor", |b| {
        b.iter(|| {
            let q = select::<User>()
                .filter(User::ACTIVE.eq(true))
                .order_by(User::ID.asc())
                .limit(50)
                .all();
            q.execute(&exec).unwrap()
        })
    });
    let user = NewUser {
        email: "bench@example.com".into(),
        ..new_users(1).remove(0)
    };
    g.bench_function("insert_rolled_back/executor", |b| {
        b.iter(|| {
            let tx = exec.begin().unwrap();
            insert::<User>()
                .values(black_box(&user))
                .affected()
                .execute(&tx)
                .unwrap();
            tx.rollback().unwrap();
        })
    });

    // The same lookup with the render cache off: the difference is what
    // caching rendered SQL saves per query.
    rupa::sql::render_cache().set_capacity(0);
    g.bench_function("get_by_id/executor_render_uncached", |b| {
        b.iter(|| get::<User>(&next()).execute(&exec).unwrap().unwrap())
    });
    rupa::sql::render_cache().set_capacity(rupa::sql::cache::DEFAULT_CAPACITY);

    let blocking = Blocking(seeded_sqlite());
    let mut next = ids();
    g.bench_function("get_by_id/blocking_executor", |b| {
        b.iter(|| {
            ready(get::<User>(&next()).execute(&blocking))
                .unwrap()
                .unwrap()
        })
    });

    let shared: Arc<dyn Users> = Arc::new(UsersRepo::new(seeded_sqlite()));
    let mut next = ids();
    g.bench_function("get_by_id/repo_shared", |b| {
        b.iter(|| pollster::block_on(shared.by_id(next())).unwrap().unwrap())
    });

    let pooled: Arc<dyn Users> = Arc::new(UsersRepo::new(Database::new(Blocking(seeded_pool()))));
    let mut next = ids();
    g.bench_function("get_by_id/repo_database", |b| {
        b.iter(|| pollster::block_on(pooled.by_id(next())).unwrap().unwrap())
    });
    g.finish();
}

/// The allocation cases' sync repository over the SQLite pool, timed: a
/// lookup by id and one by two text columns, each a statement built once.
fn sqlite_repository(c: &mut Criterion) {
    let mut g = c.benchmark_group("sqlite_repository");
    let repo = MembersRepo::new(seeded_members());
    let mut next = member_ids();
    let mut lookups = Lookups::new();

    g.bench_function("by_id", |b| b.iter(|| repo.by_id(next()).unwrap().unwrap()));
    g.bench_function("email_and_nick", |b| {
        b.iter(|| {
            let (email, nick) = lookups.next_pair();

            repo.by_email_nick(email, nick).unwrap().unwrap()
        })
    });
    g.finish();
}

fn pool(c: &mut Criterion) {
    let mut g = c.benchmark_group("pool");
    let pool = seeded_pool();
    g.bench_function("sqlite_get_and_return", |b| {
        b.iter(|| drop(pool.get().unwrap()))
    });
    g.bench_function("sqlite_begin_rollback", |b| {
        b.iter(|| pool.begin().unwrap().rollback().unwrap())
    });

    let db = Database::new(Blocking(seeded_pool()));
    g.bench_function("database_get_and_return", |b| {
        b.iter(|| drop(pollster::block_on(db.get()).unwrap()))
    });
    g.bench_function("database_begin_rollback", |b| {
        b.iter(|| pollster::block_on(async { db.begin().await.unwrap().rollback().await.unwrap() }))
    });
    g.finish();
}

fn memory(c: &mut Criterion) {
    let mut g = c.benchmark_group("memory");
    let mut db = MemoryDb::new();
    db.register::<User>();
    insert::<User>()
        .values(&new_users(ROWS))
        .affected()
        .execute(&db)
        .unwrap();
    let mut next = ids();
    g.bench_function("get_by_id", |b| {
        b.iter(|| get::<User>(&next()).execute(&db).unwrap().unwrap())
    });
    g.bench_function("insert_rolled_back", |b| {
        b.iter_batched(
            || new_users(1),
            |users| {
                let tx = db.begin().unwrap();
                let user = NewUser {
                    email: "bench@example.com".into(),
                    ..users.into_iter().next().unwrap()
                };
                insert::<User>()
                    .values(&user)
                    .affected()
                    .execute(&tx)
                    .unwrap();
                tx.rollback().unwrap();
            },
            BatchSize::SmallInput,
        )
    });
    let async_db = db.clone().into_async();
    let erased: Arc<dyn Users> = Arc::new(UsersRepo::new(Database::single(async_db)));
    let mut next = ids();
    g.bench_function("get_by_id/repo_database", |b| {
        b.iter(|| pollster::block_on(erased.by_id(next())).unwrap().unwrap())
    });
    g.finish();
}

criterion_group!(benches, sqlite, sqlite_repository, pool, memory);
criterion_main!(benches);
