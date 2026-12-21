use rupa::DialectId;
use rupa::migrate::{DatabaseSchema, Engine};

use super::support::{assert_no_planted_operator_ran, dialect, plant_operators, script};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::read;

/// Removes the schema the PostgreSQL fixture adds, which a reset may keep.
const DROP_OTHER: &str = "DROP SCHEMA IF EXISTS rupa_other CASCADE";

/// A table with a `NOT NULL` that PostgreSQL never checked its rows against.
const UNCHECKED: &str = "CREATE TABLE notes (title text, body text NOT NULL);
     ALTER TABLE notes ADD CONSTRAINT titled NOT NULL title NOT VALID;";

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

/// Whether the server takes a `NOT NULL` without checking it: PostgreSQL 18
/// and newer.
fn takes_unchecked<H: Harness>(h: &H) -> bool {
    dialect(h) == DialectId::Postgres
        && h.count("SELECT current_setting('server_version_num')::int8") >= 180_000
}

pub(super) fn case_a_not_null_that_was_never_checked_does_not_count<H: Harness>(h: &mut H) {
    if !takes_unchecked(h) {
        return;
    }

    h.execute(UNCHECKED);

    let schema = read(h);
    let nullable: Vec<bool> = schema.tables[0]
        .columns
        .iter()
        .map(|column| column.nullable)
        .collect();

    assert_eq!(nullable, [true, false]);
}

/// PostgreSQL only: the queries use no operator another schema of the search
/// path declares for the types they compare.
pub(super) fn case_reading_runs_no_planted_operator<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    if takes_unchecked(h) {
        h.execute(UNCHECKED);
    }

    plant_operators(h);

    let schema = read(h);

    assert!(
        schema
            .tables
            .iter()
            .any(|table| table.name == "planted_calls")
    );
    assert_no_planted_operator_ran(h);
}
