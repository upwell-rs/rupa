//! Migrates an in-memory SQLite database with the `db` crate's `primary`
//! stream, then generates an entity for each table it has.
//!
//! SQLite stores a `bool` as `INTEGER`, so the option for `notes.pinned` gives
//! the column its type back.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa_build::{ColumnOptions, Engine, Migrations, SchemaOptions, TableOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = db::migrations::catalog()?;
    let mut database = SqliteExecutor::open_in_memory()?;

    database.apply(&catalog)?;

    let schema = rupa_migrate::sync::read_schema(&mut database)?;
    let options = SchemaOptions::new(Engine::Sqlite)
        .table(
            "notes",
            TableOptions::new()
                .name("Note")
                .column("pinned", ColumnOptions::new().ty("bool")),
        )
        .table("tags", TableOptions::new().name("Tag"));

    Migrations::from_database("primary", schema)
        .schema(options)
        .attributes_from(&catalog)
        .compile()?;

    Ok(())
}
