//! Migrates an in-memory SQLite database with SQL, scripted and planned
//! migrations, then generates the entities of what the migrations made.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa::migrate::sync::read_schema;
use rupa_build::{ColumnOptions, Engine, Migrations, SchemaOptions, TableOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = SqliteExecutor::open_in_memory()?;

    session.apply(&rupa_schema_tests_migrations::primary::catalog()?)?;

    let schema = read_schema(&mut session)?;
    let options = SchemaOptions::new(Engine::Sqlite)
        .derive("PartialEq")
        // The default is the database's: tests write `pinned` themselves.
        .table(
            "notes",
            TableOptions::new().column("pinned", ColumnOptions::new().generated(false)),
        );

    Migrations::from_database("primary", schema)
        .schema(options)
        .compile()?;

    Ok(())
}
