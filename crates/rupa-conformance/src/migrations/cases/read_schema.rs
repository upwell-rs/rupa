use rupa::DialectId;
use rupa::migrate::{DatabaseSchema, Engine};

use super::support::{dialect, script};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::read;

/// Removes the schema the PostgreSQL fixture adds, which a reset may keep.
const DROP_OTHER: &str = "DROP SCHEMA IF EXISTS rupa_other CASCADE";

fn read<H: Harness>(h: &H) -> DatabaseSchema {
    wait!(h, super::read_schema(&mut h.connect())).expect("the schema is read")
}

pub(super) fn case_an_empty_database_has_an_empty_schema<H: Harness>(h: &mut H) {
    let engine = match dialect(h) {
        DialectId::Postgres => Engine::Postgres,
        DialectId::MySql => Engine::MySql,
        _ => Engine::Sqlite,
    };

    assert_eq!(read(h), DatabaseSchema::new(engine));
}

pub(super) fn case_everything_a_database_declares_is_read<H: Harness>(h: &mut H) {
    let dialect = dialect(h);

    if dialect == DialectId::Postgres {
        h.execute(DROP_OTHER);
    }

    h.execute(read::setup(dialect));

    let schema = read(h);

    if dialect == DialectId::Postgres {
        h.execute(DROP_OTHER);
    }

    assert_eq!(read::describe(&schema), read::expected(dialect));
}

pub(super) fn case_reading_leaves_the_history_tables_out<H: Harness>(h: &mut H) {
    let entries = [script::<H>("1", "CREATE TABLE notes (id INTEGER);")];
    let catalog = catalog(&entries);
    let mut session = h.connect();

    wait!(h, session.apply(&catalog)).expect("the table is created");

    let schema = wait!(h, super::read_schema(&mut session)).expect("the same session reads");
    let names: Vec<&str> = schema
        .tables
        .iter()
        .map(|table| table.name.as_str())
        .collect();

    assert!(h.table_exists("_rupa_migrations"));
    assert_eq!(names, ["notes"]);
}

pub(super) fn case_a_not_null_that_was_never_checked_does_not_count<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres
        || h.count("SELECT current_setting('server_version_num')::int8") < 180_000
    {
        return;
    }

    h.execute(
        "CREATE TABLE notes (title text, body text NOT NULL);
         ALTER TABLE notes ADD CONSTRAINT titled NOT NULL title NOT VALID;",
    );

    let schema = read(h);
    let nullable: Vec<bool> = schema.tables[0]
        .columns
        .iter()
        .map(|column| column.nullable)
        .collect();

    assert_eq!(nullable, [true, false]);
}
