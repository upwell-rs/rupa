//! Executors chosen at run time. Each mode erases its own executor and
//! transaction (`BoxExecutor`, `BoxTx`); `Database` is a separate erased
//! async pool, which is what `rupa::connect` returns. Erased handles have
//! `Dialect = DynDialect` and `Error = DatabaseError`, and don't stream.

use std::sync::Arc;

use rupa::drivers::sqlite::{SqliteExecutor, SqlitePool as SyncSqlitePool};
use rupa::drivers::sqlx::sqlite::SqlitePool;
use rupa::prelude::*;
use rupa::{Database, DbConfig, Dialect as _, asynchronous, sync};

use crate::model::{AsyncNotes, AsyncNotesRepo, Note, SCHEMA, note};
use crate::{Result, section, show};

/// Runs the erased walk-through; each part has its own SQLite database
/// under `dir`.
pub async fn run(dir: &crate::Scratch) -> Result<()> {
    section("chosen at run time: BoxExecutor, BoxTx, Database");
    sync_erased(&dir.url("erased-sync"))?;
    async_erased(&dir.url("erased-async")).await?;
    databases(&dir.url("database")).await?;

    Ok(())
}

/// `rupa::sync::BoxExecutor` erases a sync executor; `begin` on it returns a
/// `rupa::sync::BoxTx`.
fn sync_erased(url: &str) -> Result<()> {
    let boxed = sync::BoxExecutor::new(SyncSqlitePool::connect(&DbConfig::new(url))?);

    show("sync::BoxExecutor::new(pool)", &boxed);
    raw().sql(SCHEMA).execute::<u64>().execute(&boxed)?;

    let tx = boxed.begin()?;

    show("boxed.begin()", &tx);
    insert::<Note>()
        .value(&note(1, "erased, sync"))
        .affected()
        .execute(&tx)?;
    tx.commit()?;
    println!(
        "  dialect {:?}; {} note(s)",
        boxed.dialect().id(),
        select::<Note>().all().execute(&boxed)?.len()
    );

    Ok(())
}

/// `rupa::asynchronous::BoxExecutor` and `BoxTx`: the same in async mode.
async fn async_erased(url: &str) -> Result<()> {
    let pool = SqlitePool::connect(&DbConfig::new(url)).await?;
    let boxed = asynchronous::BoxExecutor::new(pool);

    show("asynchronous::BoxExecutor::new(pool)", &boxed);
    raw().sql(SCHEMA).execute::<u64>().execute(&boxed).await?;

    let tx = boxed.begin().await?;

    show("boxed.begin().await", &tx);
    insert::<Note>()
        .value(&note(1, "erased, async"))
        .affected()
        .execute(&tx)
        .await?;
    tx.commit().await?;

    Ok(())
}

/// `Database` erases a whole async pool and is cheap to clone. It comes from
/// `Database::new(pool)`, from one shared connection (`single`, or
/// `single_blocking` for a sync one), or from `rupa::connect(&config)`,
/// which picks the driver from the URL. `get` checks out an
/// `asynchronous::BoxExecutor`, `begin` opens an `asynchronous::BoxTx`, and
/// an async repository runs on it, also behind `Arc<dyn Trait>`.
async fn databases(url: &str) -> Result<()> {
    let from_pool = Database::new(SqlitePool::connect(&DbConfig::new(url)).await?);
    let single = Database::single_blocking(SqliteExecutor::open_in_memory()?);
    let connected = rupa::connect(&DbConfig::new("sqlite::memory:")).await?;

    show("Database::new(pool)", &from_pool);
    show("Database::single_blocking(executor)", &single);
    show("rupa::connect(&config).await", &connected);
    raw()
        .sql(SCHEMA)
        .execute::<u64>()
        .execute(&from_pool)
        .await?;

    let conn = from_pool.get().await?;
    let tx = from_pool.begin().await?;

    show("db.get().await", &conn);
    show("db.begin().await", &tx);
    insert::<Note>()
        .value(&note(1, "through Database"))
        .affected()
        .execute(&tx)
        .await?;
    tx.commit().await?;

    let shared: Arc<dyn AsyncNotes> = Arc::new(AsyncNotesRepo::new(from_pool.clone()));

    shared.add(&note(2, "through Arc<dyn AsyncNotes>")).await?;
    println!(
        "  Arc<dyn AsyncNotes> over a Database: {} notes",
        shared.all().await?.len()
    );

    Ok(())
}
