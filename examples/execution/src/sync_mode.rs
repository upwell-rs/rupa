//! Sync mode on SQLite through `rusqlite` (`rupa::sync`): a pool, a
//! checked-out connection, transactions and savepoints, streams,
//! repositories, and the transaction features SQLite refuses.

use std::num::NonZeroUsize;

use rupa::drivers::sqlite::{SqliteError, SqlitePool};
use rupa::lock::LockNamespace;
use rupa::prelude::*;
use rupa::sync::{Locking as _, Pool as _, TxConnection as _};
use rupa::{Batch, DbConfig, SecurityContext, TxError};

use crate::model::{Note, Notes as _, NotesRepo, SCHEMA, note};
use crate::{Result, section, show};

/// Batches of two rows.
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();

/// Runs the sync walk-through on the SQLite database at `url`.
pub fn run(url: &str) -> Result<()> {
    let pool = SqlitePool::connect(&DbConfig::new(url).max_connections(4))?;

    section("sync mode: SQLite through rusqlite (rupa::sync)");
    show("SqlitePool::connect(..)", &pool);
    pool_runs_queries(&pool)?;
    checked_out_connection(&pool)?;
    transactions(&pool)?;
    streaming(&pool)?;
    repositories(&pool)?;
    refused_on_sqlite(&pool)?;

    Ok(())
}

/// A pool is an `Executor`: each statement checks a connection out, runs on
/// it and returns it. `query.execute(&pool)` is the typed entry point, and returns
/// the result directly in sync mode.
fn pool_runs_queries(pool: &SqlitePool) -> Result<()> {
    raw().sql(SCHEMA).execute::<u64>().execute(pool)?;

    let added = insert::<Note>()
        .value(&note(1, "from the pool"))
        .affected()
        .execute(pool)?;
    let notes = select::<Note>().all().execute(pool)?;

    println!(
        "  query.execute(&pool): inserted {added}, read {} back",
        notes.len()
    );

    Ok(())
}

/// `Pool::get` checks one connection out: a `Pooled` guard that is an
/// `Executor`, a `TxConnection` (it carries the transaction state) and a
/// `Portal` (it streams). It returns to the pool when dropped.
fn checked_out_connection(pool: &SqlitePool) -> Result<()> {
    let conn = pool.get()?;
    let buffered = select::<Note>().all().execute(&conn)?.len();
    let streamed = select::<Note>().streamed().execute(&conn).count();

    show("pool.get()", &conn);
    println!(
        "  {buffered} note(s) buffered, {streamed} streamed; is_dirty: {}",
        conn.is_dirty()
    );

    Ok(())
}

/// `begin` opens a transaction: a `Tx` guard owning its pooled connection.
/// `begin` on a transaction opens a savepoint, one depth deeper. A `Tx`
/// dropped without `commit` rolls back, and the closure form commits on `Ok`
/// and rolls back on `Err`.
fn transactions(pool: &SqlitePool) -> Result<()> {
    let tx = pool.begin()?;

    show("pool.begin()", &tx);
    insert::<Note>()
        .value(&note(2, "in a transaction"))
        .affected()
        .execute(&tx)?;

    let savepoint = tx.begin()?;

    show("tx.begin() (a savepoint)", &savepoint);
    println!(
        "  depth: transaction {}, savepoint {}",
        tx.depth(),
        savepoint.depth()
    );
    insert::<Note>()
        .value(&note(3, "rolled back with its savepoint"))
        .affected()
        .execute(&savepoint)?;
    savepoint.rollback()?;
    tx.commit()?;

    let dropped = pool.begin()?;

    insert::<Note>()
        .value(&note(4, "dropped"))
        .affected()
        .execute(&dropped)?;
    drop(dropped);

    pool.transaction(|tx| -> std::result::Result<(), SqliteError> {
        insert::<Note>()
            .value(&note(5, "in a closure"))
            .affected()
            .execute(tx)?;

        Ok(())
    })?;

    let ids: Vec<i64> = select::<Note>()
        .all()
        .execute(pool)?
        .into_iter()
        .map(|n| n.id)
        .collect();

    println!("  committed ids {ids:?}: 3 rolled back with its savepoint, 4 was dropped");

    Ok(())
}

/// A query function that streams: users write the familiar
/// `impl Iterator`, `#[query]` builds the query (the entity is the item
/// type), and `execute` returns the iterator.
#[query(filter = title != "")]
fn titled() -> impl Iterator<Item = Note>;

/// The same query by hand: the builder's `streamed()` is what `#[query]`
/// emits.
fn titled_by_hand() -> Query<impl Iterator<Item = Note>> {
    select::<Note>().filter(Note::TITLE.ne("")).streamed()
}

/// Notes in `Vec`s of up to `size`: `Vec<T>` items take their size from
/// `batches`, a parameter here.
#[query(order_by = id, batches = $size)]
fn notes_in_batches(size: NonZeroUsize) -> impl Iterator<Item = Vec<Note>>;

/// Notes in fixed-size `Batch`es of two.
#[query(order_by = id)]
fn notes_in_pairs() -> impl Iterator<Item = Batch<2, Note>>;

/// A streamed query runs with the same `execute` as a buffered one, and
/// returns an iterator that borrows the transaction: one note at a time
/// (`streamed`), `Vec`s of up to `n` (`batches`), or fixed-size `Batch`es
/// (`batched`). While a stream is open, every other statement on that
/// connection fails with `TxError::Busy`.
fn streaming(pool: &SqlitePool) -> Result<()> {
    let tx = pool.begin()?;
    let mut titles = Vec::new();

    for note in titled().execute(&tx) {
        titles.push(note?.title);
    }

    let by_hand = titled_by_hand().execute(&tx).count();
    let sizes = notes_in_batches(TWO)
        .execute(&tx)
        .map(|batch| batch.map(|b| b.len()))
        .collect::<std::result::Result<Vec<_>, SqliteError>>()?;
    let fixed = notes_in_pairs().execute(&tx).count();

    println!("  titled().execute(&tx), a Query<impl Iterator>: {titles:?} ({by_hand} by hand)");
    println!("  notes_in_batches(2): sizes {sizes:?}; notes_in_pairs(): {fixed} batch(es)");

    let mut open = select::<Note>().streamed().execute(&tx);
    let first = open.next().transpose()?;
    let busy = select::<Note>().all().execute(&tx);

    println!(
        "  with a stream open (first row {:?}): another statement is Busy: {}",
        first.map(|n| n.id),
        matches!(busy, Err(SqliteError::Tx(TxError::Busy)))
    );
    drop(open);
    println!(
        "  stream dropped: the statement runs again ({} notes)",
        select::<Note>().all().execute(&tx)?.len()
    );
    tx.commit()?;

    Ok(())
}

/// A repository holds one `Connection`: here a borrowed pool. `open_tx`
/// returns the same repository on a new transaction, `tx` puts a repository
/// on a transaction that is already open, and any checked-out connection or
/// transaction works as well.
fn repositories(pool: &SqlitePool) -> Result<()> {
    let notes = NotesRepo::new(pool);
    let tx = notes.open_tx(None)?;

    show("NotesRepo::new(&pool)", &notes);
    show("notes.open_tx(None)", &tx);
    tx.add(&note(6, "through a repository"))?;

    let joined = notes.tx(tx.connection());

    show("notes.tx(tx.connection())", &joined);
    println!(
        "  the joined repository sees the uncommitted note: {}",
        joined.all()?.iter().any(|n| n.id == 6)
    );
    tx.commit()?;

    let conn = pool.get()?;

    println!(
        "  NotesRepo::new(&conn) on a checked-out connection: {} notes",
        NotesRepo::new(&conn).all()?.len()
    );

    Ok(())
}

/// Row-level security and advisory locks need PostgreSQL (locks: MySQL too).
/// `begin_with_security` doesn't compile on SQLite; the runtime-checked
/// `try_begin_with_security` and every lock method fail with
/// `TxError::Unsupported`.
fn refused_on_sqlite(pool: &SqlitePool) -> Result<()> {
    let context = SecurityContext::new().namespace("app").set("tenant", "42");
    let secured = match pool.try_begin_with_security(TxOptions::default(), context) {
        Ok(_) => "opened".to_owned(),
        Err(e) => e.to_string(),
    };
    let tx = pool.begin()?;
    let locked = match tx.try_lock(LockNamespace::new("example").key("notes")) {
        Ok(_) => "taken".to_owned(),
        Err(e) => e.to_string(),
    };

    println!("  try_begin_with_security: {secured}");
    println!("  tx.try_lock(key): {locked}");

    Ok(())
}
