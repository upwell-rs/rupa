//! Code written once over `C: Connection`, the one trait that every pool,
//! connection and transaction implements in both modes, static or erased.
//!
//! Typed queries run with `complete`, the generic form of
//! `query.execute(&executor)`, and rendered statements with `run_statement`;
//! `begin_tx` opens a transaction, which ends with `OpenTransaction::end_tx`.

use rupa::core::TxEnd;
use rupa::core::now;
use rupa::drivers::sqlite::SqlitePool as SyncSqlitePool;
use rupa::drivers::sqlx::sqlite::SqlitePool;
use rupa::prelude::*;
use rupa::{Database, DbConfig, OpenTransaction as _, sync};

use crate::model::{AsyncNotesRepo, Note, SCHEMA, note};
use crate::{Result, section};

/// Adds `note` in a transaction opened with `begin_tx` and committed with
/// `end_tx`, then counts the notes: one body for every connection.
pub async fn add_and_count<C>(conn: &C, note: &Note) -> std::result::Result<usize, C::Error>
where
    C: Connection + ?Sized,
{
    let tx = conn.begin_tx(TxOptions::default()).await?;

    tx.complete(insert::<Note>().value(note).affected()).await?;
    tx.end_tx(TxEnd::Commit).await?;

    Ok(conn.complete(select::<Note>().all()).await?.len())
}

/// Runs [`add_and_count`] on a sync pool, its erased form, an async pool and
/// a `Database`; then the async repository on the sync pool. Sync
/// connections return futures that are already complete, which `now` reads
/// without a runtime.
pub async fn run(dir: &crate::Scratch) -> Result<()> {
    let sync_pool = SyncSqlitePool::connect(&DbConfig::new(dir.url("generic-sync")))?;
    let boxed = sync::BoxExecutor::new(sync_pool.clone());
    let async_pool = SqlitePool::connect(&DbConfig::new(dir.url("generic-async"))).await?;
    let database = Database::new(async_pool.clone());

    section("generic code over C: Connection");
    raw().sql(SCHEMA).execute::<u64>().execute(&sync_pool)?;
    raw()
        .sql(SCHEMA)
        .execute::<u64>()
        .execute(&async_pool)
        .await?;
    println!(
        "  sync pool (now(..)):        {} note(s)",
        now(add_and_count(&sync_pool, &note(1, "sync")))?
    );
    println!(
        "  sync BoxExecutor (now(..)): {} note(s)",
        now(add_and_count(&boxed, &note(2, "sync, erased")))?
    );
    println!(
        "  async pool (.await):        {} note(s)",
        add_and_count(&async_pool, &note(1, "async")).await?
    );
    println!(
        "  Database (.await):          {} note(s)",
        add_and_count(&database, &note(2, "async, erased")).await?
    );
    println!(
        "  AsyncNotesRepo on the sync pool: {} note(s)",
        AsyncNotesRepo::new(&sync_pool).all().await?.len()
    );

    Ok(())
}
