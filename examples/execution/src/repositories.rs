//! One `#[repository]` on three drivers: rusqlite (sync), sqlx (async) and
//! the sync PostgreSQL driver. The trait is written once, with `async fn`s
//! and one streamed `fn`, so it runs on every connection; [`tour`] drives it
//! the same way on each.
//!
//! On a sync connection every future it returns is already complete, so
//! sync code reads it with `rupa::core::now(..)`, without a runtime; the
//! sync PostgreSQL driver must, because it can't run inside a tokio runtime.

use futures_util::{Stream, TryStreamExt};
use rupa::core::now;
use rupa::drivers::postgres_sync::PgPool;
use rupa::drivers::sqlite::SqlitePool as SyncSqlitePool;
use rupa::drivers::sqlx::sqlite::SqlitePool;
use rupa::prelude::*;
use rupa::{DbConfig, OpenTransaction, PortalConnection};

use crate::{Result, section};

/// A task: the database generates its id.
#[derive(Debug, Clone, PartialEq, Entity, Gettable, Deletable)]
#[entity(table = "tasks")]
pub struct Task {
    #[id(generated)]
    pub id: i64,
    pub title: String,
    pub note: Option<String>,
    pub done: bool,
}

/// What a new task needs: no id.
#[derive(Debug, Clone, Insertable)]
#[insertable(entity = Task)]
pub struct NewTask {
    pub title: String,
    pub done: bool,
}

/// A partial update of one task: `None` leaves a field as it is.
#[derive(Debug, Clone, Updatable)]
#[updatable(entity = Task)]
pub struct TaskPatch {
    #[id]
    pub id: i64,
    pub note: Option<Option<String>>,
    pub done: Option<bool>,
}

/// The tasks table on SQLite: `INTEGER PRIMARY KEY` generates the id.
const SQLITE_SCHEMA: &str = "CREATE TABLE tasks \
    (id INTEGER PRIMARY KEY, title TEXT NOT NULL, note TEXT, done BOOLEAN NOT NULL)";

/// The tasks table on PostgreSQL, private to its connection.
const POSTGRES_SCHEMA: &str = "CREATE TEMPORARY TABLE tasks \
    (id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY, title TEXT NOT NULL, note TEXT, \
    done BOOLEAN NOT NULL)";

/// Every kind of repository method: inserts that return the stored rows,
/// a lookup by id, filters, an existence check, a partial update, a delete,
/// a raw SQL statement and a streamed select. `TasksRepo<C>` implements it
/// on any `C: Connection`, pools included: on a pool, `each_titled` checks
/// a connection out on its first read, and a stream holds its pool
/// connection until it's dropped.
#[repository]
pub trait Tasks: Send + Sync {
    #[query(insert, returning)]
    async fn create(&self, task: &NewTask) -> Result<Task, rupa::DatabaseError>;

    #[query(insert, returning)]
    async fn create_many(&self, tasks: &[NewTask]) -> Result<Vec<Task>, rupa::DatabaseError>;

    #[query(get)]
    async fn get(&self, id: i64) -> Result<Option<Task>, rupa::DatabaseError>;

    #[query(filter = done == $done, order_by = id)]
    async fn by_done(&self, done: bool) -> Result<Vec<Task>, rupa::DatabaseError>;

    #[query(filter = title like $pattern, order_by = id)]
    async fn matching(&self, pattern: &str) -> Result<Vec<Task>, rupa::DatabaseError>;

    #[query(entity = Task, filter = done == false)]
    async fn any_open(&self) -> Result<bool, rupa::DatabaseError>;

    #[query(update)]
    async fn patch(&self, patch: &TaskPatch) -> Result<bool, rupa::DatabaseError>;

    #[query(delete, entity = Task)]
    async fn remove(&self, id: i64) -> Result<bool, rupa::DatabaseError>;

    #[query(sql = "UPDATE tasks SET done = TRUE WHERE title LIKE $pattern")]
    async fn finish_matching(&self, pattern: &str) -> Result<u64, rupa::DatabaseError>;

    #[query(filter = title like $pattern, order_by = id)]
    fn each_titled(&self, pattern: &str) -> impl Stream<Item = Result<Task, rupa::DatabaseError>>;
}

/// A new, open task.
fn new_task(title: &str) -> NewTask {
    NewTask {
        title: title.into(),
        done: false,
    }
}

/// Drives `tasks` through every method and both transaction endings, and
/// prints what each step returned. The same body runs on all three drivers.
///
/// The transaction bounds name `'c`, the borrow `open_tx` takes: written
/// `for<'t>`, they would demand a `'static` connection. `each_titled` is
/// `TasksRepo`'s own unboxed method, which streams on a connection of
/// either mode, a `PortalConnection`: through the async trait, a sync
/// pool's cursor, which isn't `Send`, can't be lent.
pub async fn tour<'c, C>(driver: &str, tasks: &'c TasksRepo<C>) -> Result<()>
where
    C: PortalConnection + Sync,
    TasksRepo<C>: Tasks,
    C::Tx<'c>: OpenTransaction + Sync,
    TasksRepo<C::Tx<'c>>: Tasks,
{
    let batch = tasks
        .create_many(&[new_task("write docs"), new_task("write tests")])
        .await?;
    let release = tasks.create(&new_task("cut the release")).await?;
    let patched = tasks
        .patch(&TaskPatch {
            id: release.id,
            note: Some(Some("after the docs".into())),
            done: None,
        })
        .await?;
    let note = tasks.get(release.id).await?.and_then(|t| t.note);
    let writing = tasks.matching("write%").await?.len();
    let finished = tasks.finish_matching("%docs%").await?;

    let tx = tasks.open_tx(None).await?;

    tx.create(&new_task("rolled back")).await?;
    tx.rollback().await?;

    let rolled_back = tasks.matching("rolled back").await?.is_empty();

    let tx = tasks.open_tx(None).await?;
    let removed = tx.remove(batch[1].id).await?;

    tx.commit().await?;

    let streamed: Vec<String> = tasks
        .each_titled("%e%")
        .map_ok(|t| t.title)
        .try_collect()
        .await?;

    let done: Vec<String> = tasks
        .by_done(true)
        .await?
        .into_iter()
        .map(|t| t.title)
        .collect();
    let open: Vec<String> = tasks
        .by_done(false)
        .await?
        .into_iter()
        .map(|t| t.title)
        .collect();

    println!("  {driver}:");
    println!(
        "    created ids {:?} + {}; patched {patched}, note {note:?}; {writing} match 'write%'",
        batch.iter().map(|t| t.id).collect::<Vec<_>>(),
        release.id
    );
    println!(
        "    raw SQL finished {finished}; rolled-back create gone: {rolled_back}; removed in a committed tx: {removed}"
    );
    println!("    streamed from the pool, one row at a time: {streamed:?}");
    println!(
        "    done {done:?}, open {open:?}, any open: {}",
        tasks.any_open().await?
    );

    Ok(())
}

/// The repository on a rusqlite pool, read with `now(..)`.
pub fn on_rusqlite(url: &str) -> Result<()> {
    let pool = SyncSqlitePool::connect(&rupa::DbConfig::new(url))?;

    section("one #[repository] on three drivers");
    raw().sql(SQLITE_SCHEMA).execute::<u64>().execute(&pool)?;
    now(tour("rusqlite pool, now(..)", &TasksRepo::new(&pool)))
}

/// The repository on a sqlx pool, awaited.
pub async fn on_sqlx(url: &str) -> Result<()> {
    let pool = SqlitePool::connect(&rupa::DbConfig::new(url)).await?;

    raw()
        .sql(SQLITE_SCHEMA)
        .execute::<u64>()
        .execute(&pool)
        .await?;
    tour("sqlx pool, .await", &TasksRepo::new(&pool)).await
}

/// The repository on a PostgreSQL pool of one connection, read with
/// `now(..)`: the table is temporary, so it exists only on that connection,
/// which every checkout returns.
pub fn on_postgres(url: &str) -> Result<()> {
    let pool = PgPool::connect(&DbConfig::new(url).max_connections(1))?;

    raw().sql(POSTGRES_SCHEMA).execute::<u64>().execute(&pool)?;
    now(tour("postgres pool, now(..)", &TasksRepo::new(&pool)))
}
