//! The SQLite databases the cases run on: their tables and seeded rows.

use rupa::prelude::*;
use rupa::sync::Pool as _;
use rupa::{CanInsert, Insertable, PoolConfig, Relation};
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
    seed_rows::<Member>(exec, &members(), "members seeded");
}

/// Inserts `rows` into the table of `T`; `seeded` says what a failure lacks.
fn seed_rows<T>(exec: &SqliteExecutor, rows: &[T], seeded: &str)
where
    T: Relation + CanInsert + Insertable<T>,
{
    insert::<T>()
        .values(rows)
        .affected()
        .execute(exec)
        .expect(seeded);
}

fn seed(exec: &mut SqliteExecutor) {
    create_tables(exec, MEMBERS_SQLITE_DDL);
    create_tables(exec, HANDLES_SQLITE_DDL);
    seed_members(exec);
    seed_rows::<Handle>(exec, &handles(), "handles seeded");
    create_tables(exec, SEATS_SQLITE_DDL);
    seed_rows::<Seat>(exec, &seats(), "seats seeded");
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
