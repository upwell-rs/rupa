use rupa::DialectId;
use rupa::migrate::{DatabaseSchema, Engine};

use super::support::{dialect, script};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::read;

/// Removes the schema the PostgreSQL fixture adds, which a reset may keep.
const DROP_OTHER: &str = "DROP SCHEMA IF EXISTS rupa_other CASCADE";

/// Plants the operators a catalog query could use, for every pair of the
/// types it compares, in `public`: it is on the search path, and a reset drops
/// it. Their function records each call, and costs so little that the planner
/// tries it before a condition's other operators.
const PLANTED: &str = r#"
CREATE TABLE planted_calls (left_type text, right_type text);
DO $do$
DECLARE
    kinds text[] := ARRAY['oid', 'regclass', 'name', 'text', '"char"', 'int2', 'int4', 'int2[]'];
    l text;
    r text;
    operator text;
BEGIN
    FOREACH l IN ARRAY kinds LOOP
        FOREACH r IN ARRAY kinds LOOP
            EXECUTE pg_catalog.format(
                'CREATE FUNCTION public.planted(%s, %s) RETURNS boolean COST 0.0001 LANGUAGE plpgsql AS
                 $$BEGIN INSERT INTO public.planted_calls VALUES (%L, %L); RETURN false; END$$',
                l, r, l, r
            );

            FOREACH operator IN ARRAY ARRAY['=', '<>', '>', '~', '!~', '-'] LOOP
                EXECUTE pg_catalog.format(
                    'CREATE OPERATOR public.%s (LEFTARG = %s, RIGHTARG = %s, FUNCTION = public.planted)',
                    operator, l, r
                );
            END LOOP;
        END LOOP;
    END LOOP;
END
$do$;
"#;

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
    const CALLS: &str = "SELECT count(*) FROM planted_calls";

    if dialect(h) != DialectId::Postgres {
        return;
    }

    if takes_unchecked(h) {
        h.execute(UNCHECKED);
    }

    h.execute(PLANTED);

    let schema = read(h);

    assert!(
        schema
            .tables
            .iter()
            .any(|table| table.name == "planted_calls")
    );
    assert_eq!(h.count(CALLS), 0, "reading ran a planted operator");

    h.execute("DO $$ BEGIN PERFORM 0::oid = 0::regclass; END $$;");

    assert_eq!(h.count(CALLS), 1, "the planted operators run when used");
}
