//! What needs PostgreSQL: secured transactions (`SecureTx`), transaction
//! and session advisory locks (`Locking`, `SessionLocking`, `SessionLock`),
//! and batches read through a server-side cursor (`DECLARE` + `FETCH n`).
//! Runs on the sync driver when `RUPA_EXAMPLE_POSTGRES_URL` is set.

use std::num::NonZeroUsize;

use rupa::drivers::postgres_sync::{PgConn, PgPool};
use rupa::lock::LockNamespace;
use rupa::prelude::*;
use rupa::sync::{Locking as _, Pool as _, SessionLocking as _, TxConnection as _};
use rupa::{DbConfig, SecurityContext};

use crate::model::{Note, note};
use crate::{Result, section, show};

/// The table, private to the connection that creates it.
const SCHEMA: &str = "CREATE TEMPORARY TABLE notes (id BIGINT PRIMARY KEY, title TEXT NOT NULL)";

/// Batches of two rows.
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();

/// Runs the PostgreSQL walk-through, or says how to.
pub fn run_if_configured() -> Result<()> {
    let Ok(url) = std::env::var("RUPA_EXAMPLE_POSTGRES_URL") else {
        section("PostgreSQL: skipped");
        println!("  set RUPA_EXAMPLE_POSTGRES_URL=postgres://user:password@host/db to run it");

        return Ok(());
    };
    let pool = PgPool::connect(&DbConfig::new(&url).max_connections(2))?;
    let conn = pool.get()?;
    let other = pool.get()?;

    section("PostgreSQL: security, advisory locks, cursor batches (sync driver)");
    raw().sql(SCHEMA).execute::<u64>().execute(&conn)?;
    security(&conn)?;
    locks(&conn, &other)?;
    cursor_batches(&conn)?;
    crate::repositories::on_postgres(&url)?;

    Ok(())
}

/// `begin_with_security` opens a transaction with a `SecurityContext`
/// applied (`set_config`, `SET LOCAL ROLE`), in one step. It compiles only
/// where the dialect has native row-level security. A `SecureTx` is an
/// executor, a transaction and a portal like the `Tx` it wraps.
fn security(conn: &PgConn) -> Result<()> {
    let context = SecurityContext::new().namespace("app").set("tenant", "42");
    let secure = conn.begin_with_security(TxOptions::default(), context)?;

    show("conn.begin_with_security(..)", &secure);
    insert::<Note>()
        .value(&note(1, "as tenant 42"))
        .affected()
        .execute(&secure)?;
    println!(
        "  context {:?}; streamed inside it: {} note(s)",
        secure.context(),
        select::<Note>().streamed().execute(&secure).count()
    );
    secure.commit()?;

    Ok(())
}

/// A transaction lock (`Locking`) lasts until its transaction ends; a
/// session lock (`SessionLocking`) lasts until its `SessionLock` guard is
/// dropped. Take session locks on one connection, never on a pool.
fn locks(conn: &PgConn, other: &PgConn) -> Result<()> {
    let key = LockNamespace::new("example").key("notes");
    let tx = conn.begin()?;
    let held = tx.lock(key)?;
    let rival = other.begin()?;

    println!(
        "  tx.lock(key) holds {}; another session's try_lock gets it: {}",
        held.key(),
        rival.try_lock(key)?.is_some()
    );
    rival.rollback()?;
    tx.commit()?;

    let session = conn.lock_session(key)?;

    show("conn.lock_session(key)", &session);
    println!(
        "  while held, another session's try_lock_session gets it: {}",
        other.try_lock_session(key)?.is_some()
    );
    drop(session);
    println!(
        "  after the guard dropped: {}",
        other.try_lock_session(key)?.is_some()
    );

    Ok(())
}

/// Inside a transaction, `batches(n)` declares a cursor and reads it with
/// `FETCH n`. Dropping the stream early closes the cursor, so the
/// connection is clean for its next statement.
fn cursor_batches(conn: &PgConn) -> Result<()> {
    for id in 2..=5 {
        insert::<Note>()
            .value(&note(id, "batched"))
            .affected()
            .execute(conn)?;
    }

    let tx = conn.begin()?;
    let sizes = select::<Note>()
        .batches(TWO)
        .execute(&tx)
        .map(|batch| batch.map(|b| b.len()))
        .collect::<std::result::Result<Vec<_>, _>>()?;

    println!("  ..batches(2).execute(&tx) through DECLARE/FETCH 2: sizes {sizes:?}");

    let mut open = select::<Note>().batches(TWO).execute(&tx);
    let first = open.next().transpose()?.map(|b| b.len());

    drop(open);
    println!(
        "  dropped after one batch of {first:?}: is_dirty {}",
        conn.is_dirty()
    );
    tx.commit()?;

    Ok(())
}
