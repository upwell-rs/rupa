use rupa::migrate::{DatabaseSchema, ReadError, StateError, VersionScheme, postgres_statements};
use rupa::{DialectId, Execute as _, raw};

use super::planted::{CATALOG_PROBE, assert_no_planted_operator_ran, plant_operators};
use super::support::{dialect, engine, script, server_version};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::read;

/// Removes the schema the PostgreSQL fixture adds, which a reset may keep.
const DROP_OTHER: &str = "DROP SCHEMA IF EXISTS rupa_other CASCADE";

/// A table with a `NOT NULL` that PostgreSQL never checked its rows against.
const UNCHECKED: &str = "CREATE TABLE notes (title text, body text NOT NULL);
     ALTER TABLE notes ADD CONSTRAINT titled NOT NULL title NOT VALID;";

/// A function that gives the cost PostgreSQL's planner expects of a statement.
const PLANNED_COST: &str = "CREATE FUNCTION planned_cost(statement text) RETURNS int8
     LANGUAGE plpgsql AS $body$
     DECLARE plan json;
     BEGIN
         EXECUTE 'EXPLAIN (FORMAT JSON) ' || statement INTO plan;
         RETURN (plan -> 0 -> 'Plan' ->> 'Total Cost')::numeric::int8;
     END $body$;";

/// PostgreSQL's default `jit_above_cost`, past which it compiles a query
/// before running it.
const JIT_ABOVE_COST: i64 = 100_000;

/// Hundreds of domains, some over another domain, each with a column, and the
/// statistics the planner expects them from.
const MANY_DOMAINS: &str = "DO $body$
     BEGIN
         CREATE TABLE crowded ();
         FOR i IN 1..500 LOOP
             EXECUTE format('CREATE DOMAIN crowded_%s AS %s', i,
                 CASE WHEN i % 5 = 0 THEN 'crowded_' || (i - 1) ELSE 'integer' END);
             EXECUTE format('ALTER TABLE crowded ADD c%1$s crowded_%1$s', i);
         END LOOP;
     END $body$;
     ANALYZE;";

fn read<H: Harness>(h: &H) -> DatabaseSchema {
    wait!(h, super::read_schema(&mut h.connect())).expect("the schema is read")
}

pub(super) fn case_an_empty_database_has_an_empty_schema<H: Harness>(h: &mut H) {
    assert_eq!(read(h), DatabaseSchema::new(engine(h)));
}

/// PostgreSQL only: no statement of a read is planned as costly enough for the
/// JIT, however many domains there are. Compiling one takes far longer than
/// running it. A reset drops what this creates.
pub(super) fn case_reading_stays_below_the_jit_limit<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    h.execute(PLANNED_COST);
    h.execute(MANY_DOMAINS);

    for (name, statement) in postgres_statements() {
        let cost = h.count(&format!("SELECT planned_cost($query${statement}$query$)"));

        assert!(
            cost < JIT_ABOVE_COST,
            "the {name} statement is planned at {cost}, past the JIT limit"
        );
    }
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
    server_version(h) >= Some(180_000)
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
    assert_no_planted_operator_ran(h, CATALOG_PROBE);
}

/// The driver's error a failed read reports as its source.
fn refusal<E: std::error::Error + 'static>(result: Result<DatabaseSchema, ReadError<E>>) -> String {
    let error = result.expect_err("the catalog cannot be read");

    assert!(matches!(error, ReadError::Database(_)), "{error:?}");

    std::error::Error::source(&error)
        .expect("a failed query has a source")
        .downcast_ref::<E>()
        .expect("the source is the driver's error")
        .to_string()
}

/// Makes every later catalog query of `session` fail: ends its connection
/// from within, or damages the schema SQLite reads again. A statement that
/// ends its own connection reports that as an error, which is ignored.
fn break_catalog<H: Harness>(h: &H, session: &H::Session) {
    let end = match dialect(h) {
        DialectId::Postgres => "SELECT pg_terminate_backend(pg_backend_pid())",
        DialectId::MySql => "KILL CONNECTION_ID()",
        _ => {
            return h.execute(
                "CREATE TABLE notes (id INTEGER);
                 PRAGMA writable_schema = ON;
                 UPDATE sqlite_schema SET sql = 'damaged';
                 PRAGMA schema_version = 1000;",
            );
        }
    };

    let _ = wait!(h, raw().sql(end).affected().execute(session));
}

pub(super) fn case_a_failed_catalog_query_reports_the_drivers_error<H: Harness>(h: &mut H) {
    let mut session = h.connect();

    wait!(h, super::read_schema(&mut session)).expect("the catalog is read before");
    break_catalog(h, &session);

    let refusal = refusal(wait!(h, super::read_schema(&mut session)));

    assert_ne!(refusal, StateError::InRun.to_string());
}

pub(super) fn case_a_session_inside_a_run_refuses_to_read<H: Harness>(h: &mut H) {
    let mut session = h.connect();

    wait!(h, session.acquire("primary", VersionScheme::Numbered)).expect("the run starts");

    let refusal = refusal(wait!(h, super::read_schema(&mut session)));

    assert_eq!(refusal, StateError::InRun.to_string());

    wait!(h, session.release()).expect("the run goes on");
    wait!(h, super::read_schema(&mut session)).expect("after the run the session reads");
}

/// MySQL only: a key into another database names it. The process id keeps
/// that database apart from another suite's on the same server.
pub(super) fn case_a_foreign_key_names_another_database<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::MySql {
        return;
    }

    let other = format!("rupa_other_{}", std::process::id());

    h.execute(&format!(
        "CREATE DATABASE {other};
         CREATE TABLE {other}.people (id INT PRIMARY KEY);
         CREATE TABLE visits (visitor INT, FOREIGN KEY (visitor) REFERENCES {other}.people (id));"
    ));

    let schema = wait!(h, super::read_schema(&mut h.connect()));

    h.execute(&format!("DROP TABLE visits; DROP DATABASE {other};"));

    let schema = schema.expect("the schema is read");

    assert_eq!(schema.tables.len(), 1, "only the selected database is read");

    let [key] = schema.tables[0].foreign_keys.as_slice() else {
        panic!("one foreign key is read: {schema:?}");
    };

    assert_eq!(key.schema.as_deref(), Some(other.as_str()));
    assert_eq!(key.table, "people");
    assert_eq!(key.references, ["id"]);
}
