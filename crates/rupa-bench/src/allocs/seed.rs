//! The SQLite databases the cases run on: their tables and seeded rows.

use rupa::PoolConfig;
use rupa::prelude::*;
use rupa::sync::Pool as _;
use rupa_driver_rusqlite::{SqliteExecutor, SqliteManager, SqlitePool, SqliteTarget};

use super::model::{
    HANDLES_SQLITE_DDL, Handle, MEMBERS_SQLITE_DDL, Member, SEATS_SQLITE_DDL, Seat, handles,
    members, seats,
};

/// Runs the statements of `ddl` on `exec`.
pub(super) fn create_tables(exec: &mut SqliteExecutor, ddl: &str) {
    exec.connection()
        .execute_batch(ddl)
        .expect("tables created");
}

/// An in-memory SQLite database with the tables of `ddl`.
pub fn database(ddl: &str) -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("SQLite opens");

    create_tables(&mut exec, ddl);

    exec
}

/// Inserts [`members`] into their table.
pub fn seed_members(exec: &SqliteExecutor) {
    insert::<Member>()
        .values(&members())
        .affected()
        .execute(exec)
        .expect("members seeded");
}

fn seed(exec: &mut SqliteExecutor) {
    create_tables(exec, MEMBERS_SQLITE_DDL);
    create_tables(exec, HANDLES_SQLITE_DDL);
    seed_members(exec);
    insert::<Handle>()
        .values(&handles())
        .affected()
        .execute(exec)
        .expect("handles seeded");
    create_tables(exec, SEATS_SQLITE_DDL);
    insert::<Seat>()
        .values(&seats())
        .affected()
        .execute(exec)
        .expect("seats seeded");
}

/// An in-memory SQLite database seeded as [`seeded_pool`] is.
pub(super) fn seeded_executor() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("SQLite opens");

    seed(&mut exec);

    exec
}

/// An in-memory SQLite pool (one connection) with the seeded members.
pub fn seeded_pool() -> SqlitePool {
    let manager = SqliteManager::new(SqliteTarget::Memory);
    let pool = SqlitePool::new(manager, &PoolConfig::default()).expect("pool opens");

    seed(&mut pool.get().expect("connection checked out"));

    pool
}
