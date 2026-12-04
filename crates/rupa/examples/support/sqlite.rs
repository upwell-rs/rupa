use rupa::drivers::sqlite::SqlitePool;
use rupa::sql::script::{Grammar, Script};
use rupa::{DbConfig, Execute as _, raw};

/// An in-memory SQLite pool with `schema`, `;`-separated statements without
/// triggers, applied.
pub fn open(schema: &'static str) -> Result<SqlitePool, Box<dyn std::error::Error>> {
    let pool = SqlitePool::connect(&DbConfig::new("sqlite::memory:"))?;

    for statement in Script::parse(schema, Grammar::Sqlite)?.statements() {
        raw().sql(statement).execute::<u64>().execute(&pool)?;
    }

    Ok(pool)
}
