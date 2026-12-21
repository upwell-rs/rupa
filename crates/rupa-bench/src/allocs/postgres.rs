//! The same lookups against a real Postgres, on a current-thread tokio
//! runtime: the connection task runs on the measuring thread, so its
//! allocations are counted with the call that caused them.

use std::hint::black_box;
use std::rc::Rc;
use std::sync::Arc;

use rupa::Database;
use rupa::asynchronous::Pool as _;
use rupa::prelude::*;
use rupa_driver_tokio_postgres::PgPool;
use tokio::runtime::Builder;

use super::cases::{Case, Lookups, ids};
use super::model::{AsyncMembers, AsyncMembersRepo, MEMBERS_POSTGRES_DDL, Member, members};

/// The names of the Postgres cases, known without a server.
pub const POSTGRES_CASES: [&str; 4] = [
    "postgres/pool_checkout_return",
    "postgres/executor_by_id",
    "postgres/dyn_repo_database_by_id",
    "postgres/dyn_repo_database_email_and_nick",
];

/// The Postgres cases, against the database at `url`, which they may write
/// to: the `members` table is dropped and seeded.
pub fn postgres(url: &str) -> Vec<Case> {
    let [checkout_name, exec_name, repo_name, filter_name] = POSTGRES_CASES;
    let rt = Rc::new(
        Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime"),
    );
    let pool = rt.block_on(seeded_pool(url));
    let conn = rt.block_on(pool.get()).expect("connection checked out");
    let erased: Arc<dyn AsyncMembers> = Arc::new(AsyncMembersRepo::new(Database::new(pool)));
    let erased_filter = Arc::clone(&erased);
    let checkout = rt.block_on(connect(url));
    let (rt_exec, rt_repo, rt_filter, rt_pool) = (
        Rc::clone(&rt),
        Rc::clone(&rt),
        Rc::clone(&rt),
        Rc::clone(&rt),
    );
    let (mut exec_id, mut repo_id) = (ids(), ids());
    let mut lookup = Lookups::new();

    vec![
        Case::new(checkout_name, None, move || {
            drop(black_box(rt_pool.block_on(checkout.get())).expect("checked out"));
        }),
        Case::new(exec_name, None, move || {
            let id = exec_id();

            black_box(rt_exec.block_on(get::<Member>(&id).execute(&conn))).expect("runs");
        }),
        Case::new(repo_name, None, move || {
            black_box(rt_repo.block_on(erased.by_id(repo_id()))).expect("runs");
        }),
        Case::new(filter_name, None, move || {
            let (email, nick) = lookup.next_pair();

            black_box(rt_filter.block_on(erased_filter.by_email_nick(email, nick))).expect("runs");
        }),
    ]
}

async fn connect(url: &str) -> PgPool {
    PgPool::connect(&DbConfig::new(url).max_connections(2))
        .await
        .expect("Postgres reachable")
}

async fn seeded_pool(url: &str) -> PgPool {
    let pool = connect(url).await;
    let conn = pool.get().await.expect("connection checked out");

    conn.client()
        .batch_execute(MEMBERS_POSTGRES_DDL)
        .await
        .expect("members table created");
    insert::<Member>()
        .values(&members())
        .affected()
        .execute(&conn)
        .await
        .expect("members seeded");

    pool
}
