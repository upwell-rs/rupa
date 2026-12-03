//! Async mode on SQLite through sqlx (`rupa::asynchronous`): the same names
//! as sync mode, whose methods return futures. Plus `Blocking`, which runs a
//! sync driver behind the async traits.

use futures_util::{Stream, StreamExt, TryStreamExt};
use rupa::asynchronous::{Blocking, Pool as _, TxConnection as _};
use rupa::drivers::sqlite::SqliteExecutor;
use rupa::drivers::sqlx::SqlxError;
use rupa::drivers::sqlx::sqlite::SqlitePool;
use rupa::prelude::*;
use rupa::{DbConfig, TxError};

use crate::model::{AsyncNotesRepo, Note, SCHEMA, note};
use crate::{Result, section, show};

/// Runs the async walk-through on the SQLite database at `url`.
pub async fn run(url: &str) -> Result<()> {
    let pool = SqlitePool::connect(&DbConfig::new(url).max_connections(4)).await?;

    section("async mode: SQLite through sqlx (rupa::asynchronous)");
    show("SqlitePool::connect(..).await", &pool);
    pool_and_connection(&pool).await?;
    transactions(&pool).await?;
    streaming(&pool).await?;
    repositories(&pool).await?;
    blocking().await?;

    Ok(())
}

/// The pool and a checked-out connection, as in sync mode, with `.await`.
async fn pool_and_connection(pool: &SqlitePool) -> Result<()> {
    raw().sql(SCHEMA).execute::<u64>().execute(pool).await?;
    insert::<Note>()
        .value(&note(1, "from the async pool"))
        .affected()
        .execute(pool)
        .await?;

    let conn = pool.get().await?;

    show("pool.get().await", &conn);
    println!(
        "  {} note(s) on the checked-out connection; is_dirty: {}",
        select::<Note>().all().execute(&conn).await?.len(),
        conn.is_dirty()
    );

    Ok(())
}

/// Transactions, savepoints and the closure form, with `.await`. The closure
/// is an async closure.
async fn transactions(pool: &SqlitePool) -> Result<()> {
    let tx = pool.begin().await?;

    show("pool.begin().await", &tx);
    insert::<Note>()
        .value(&note(2, "in a transaction"))
        .affected()
        .execute(&tx)
        .await?;

    let savepoint = tx.begin().await?;

    show("tx.begin().await (a savepoint)", &savepoint);
    insert::<Note>()
        .value(&note(3, "rolled back with its savepoint"))
        .affected()
        .execute(&savepoint)
        .await?;
    savepoint.rollback().await?;
    tx.commit().await?;

    pool.transaction(async |tx| {
        insert::<Note>()
            .value(&note(4, "in an async closure"))
            .affected()
            .execute(tx)
            .await?;

        Ok::<(), SqlxError>(())
    })
    .await?;

    let ids: Vec<i64> = select::<Note>()
        .all()
        .execute(pool)
        .await?
        .into_iter()
        .map(|n| n.id)
        .collect();

    println!("  committed ids {ids:?}: 3 rolled back with its savepoint");

    Ok(())
}

/// A query function that streams in async mode: `impl Stream`. A
/// `Query<impl Iterator>` doesn't compile on an async transaction; the
/// `Query<Rows<Note>>` that `streamed()` builds runs in both modes.
fn titled() -> Query<impl Stream<Item = Note>> {
    select::<Note>().filter(Note::TITLE.ne("")).streamed()
}

/// A streamed query in async mode returns a `Stream`, with no `.await`. The
/// busy contract is the same.
async fn streaming(pool: &SqlitePool) -> Result<()> {
    let tx = pool.begin().await?;
    let notes: Vec<Note> = titled().execute(&tx).try_collect().await?;

    println!(
        "  titled().execute(&tx), a Query<impl Stream>: {} note(s)",
        notes.len()
    );

    let mut open = select::<Note>().streamed().execute(&tx);
    let first = open.next().await.transpose()?;
    let busy = select::<Note>().all().execute(&tx).await;

    println!(
        "  with a stream open (first row {:?}): another statement is Busy: {}",
        first.map(|n| n.id),
        matches!(busy, Err(SqlxError::Tx(TxError::Busy)))
    );
    drop(open);
    tx.commit().await?;

    Ok(())
}

/// The async repository on the async pool, and on a transaction.
async fn repositories(pool: &SqlitePool) -> Result<()> {
    let notes = AsyncNotesRepo::new(pool);
    let tx = notes.open_tx(None).await?;

    show("AsyncNotesRepo::new(&pool)", &notes);
    show("notes.open_tx(None).await", &tx);
    tx.add(&note(5, "through an async repository")).await?;
    tx.commit().await?;
    println!("  {} notes after commit", notes.all().await?.len());

    Ok(())
}

/// `Blocking` puts a sync executor behind the async traits: each call runs
/// the statement at once and returns a completed future. It blocks the
/// calling thread, so inside a runtime an async driver is the better choice.
async fn blocking() -> Result<()> {
    let blocking = Blocking(SqliteExecutor::open_in_memory()?);

    show("Blocking(SqliteExecutor::open_in_memory()?)", &blocking);
    raw()
        .sql(SCHEMA)
        .execute::<u64>()
        .execute(&blocking)
        .await?;

    let tx = blocking.begin().await?;

    show("blocking.begin().await", &tx);
    insert::<Note>()
        .value(&note(1, "sync driver, async traits"))
        .affected()
        .execute(&tx)
        .await?;
    tx.commit().await?;
    println!(
        "  {} note(s) through Blocking",
        select::<Note>().all().execute(&blocking).await?.len()
    );

    Ok(())
}
