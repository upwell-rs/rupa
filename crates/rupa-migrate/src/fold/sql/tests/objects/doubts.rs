//! What a check doesn't refuse, since a database may run it, and what it
//! warns of.

use super::super::check::{assert_never_refused, check_on, scripts};
use crate::Engine::{self, MySql, Postgres, Sqlite};
use crate::fold::Unknown;

/// SQL a PostgreSQL target may run however it came to its schema.
const POSTGRES: &str = include_str!("postgres.sql");

/// As [`POSTGRES`], for MySQL.
const MYSQL: &str = include_str!("mysql.sql");

/// As [`POSTGRES`], for SQLite.
const SQLITE: &str = include_str!("sqlite.sql");

/// What a check of `migrations` finds that no step made.
fn unknown(engine: Engine, migrations: &[&'static str]) -> Vec<String> {
    check_on(engine, &scripts(migrations))
        .unwrap_or_else(|refused| panic!("{engine:?}, {migrations:?}: {refused}"))
        .unknown
        .iter()
        .map(|unknown| match unknown {
            Unknown::Name(object) => object.to_string(),
            other => panic!("a name: {other:?}"),
        })
        .collect()
}

#[test]
fn no_run_the_database_takes_is_refused_from_any_statement_on() {
    assert_never_refused(Postgres, POSTGRES, "DO $$ BEGIN NULL; END $$");
    assert_never_refused(MySql, MYSQL, "CALL setup()");
    assert_never_refused(Sqlite, SQLITE, "PRAGMA writable_schema = ON");
}

#[test]
fn a_name_no_migration_creates_is_warned_of() {
    for (engine, sql, expected) in [
        (Postgres, "DROP FUNCTION f(int)", "function `f(integer)`"),
        (Postgres, "ALTER FUNCTION f RENAME TO g", "function `f`"),
        (Postgres, "ALTER VIEW v RENAME TO w", "view `v`"),
        (Postgres, "DROP SEQUENCE s", "sequence `s`"),
        (Postgres, "DROP SCHEMA app CASCADE", "schema `app`"),
        (Postgres, "DROP EXTENSION citext", "extension `citext`"),
        (Postgres, "DROP TRIGGER x ON t", "table `t`"),
        (
            Postgres,
            "CREATE TABLE t (a int); DROP TRIGGER x ON t",
            "trigger `x` on table `t`",
        ),
        (
            Postgres,
            "CREATE TABLE t (a int);
             CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "function `f()`",
        ),
        (MySql, "DROP EVENT e", "event `e`"),
        (MySql, "DROP TRIGGER x", "trigger `x`"),
        (Sqlite, "DROP VIEW v", "view `v`"),
        (Sqlite, "DROP TRIGGER x", "trigger `x`"),
    ] {
        assert_eq!(unknown(engine, &[sql]), [expected], "{sql}");
    }
}

#[test]
fn what_a_server_or_an_extension_has_isnt_warned_of() {
    for sql in [
        "CREATE TABLE t (a int); CREATE TRIGGER x BEFORE UPDATE ON t FOR EACH ROW \
         EXECUTE FUNCTION suppress_redundant_updates_trigger()",
        "CREATE EXTENSION moddatetime; CREATE TABLE t (a int); CREATE TRIGGER x \
         BEFORE UPDATE ON t FOR EACH ROW EXECUTE PROCEDURE moddatetime(a)",
        "CREATE EXTENSION postgis; DROP FUNCTION st_area(geometry)",
        "ALTER SCHEMA public OWNER TO someone; CREATE SCHEMA IF NOT EXISTS public",
        "ALTER EXTENSION plpgsql UPDATE",
        "DO $$ BEGIN NULL; END $$; DROP FUNCTION f(int); DROP VIEW v",
    ] {
        assert_eq!(unknown(Postgres, &[sql]), [""; 0], "{sql}");
    }
}

#[test]
fn what_may_have_changed_isnt_refused() {
    for migrations in [
        [
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            "DO $$ BEGIN DROP FUNCTION f(); END $$",
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        ],
        [
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'; DROP FUNCTION f()",
            "SELECT app.setup()",
            "DROP FUNCTION f()",
        ],
        [
            "CREATE FUNCTION app.f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            "DROP FUNCTION f()",
            "DROP FUNCTION app.f()",
        ],
        [
            "CREATE VIEW v AS SELECT 1 AS a; DROP VIEW v",
            "CREATE VIEW app.v AS SELECT 1 AS a",
            "DROP VIEW v",
        ],
        [
            "CREATE FUNCTION f(mood) RETURNS int LANGUAGE sql AS 'SELECT 1'",
            "DROP FUNCTION f(public.mood)",
            "CREATE FUNCTION f(mood) RETURNS int LANGUAGE sql AS 'SELECT 1'",
        ],
        [
            "CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1'; DROP FUNCTION f(int)",
            "CREATE EXTENSION legacy",
            "DROP FUNCTION f(int)",
        ],
        [
            "CREATE TYPE mood AS ENUM ('a'); CREATE TABLE t (a text DEFAULT 'a'::mood)",
            "DO $$ BEGIN ALTER TABLE t ALTER a DROP DEFAULT; END $$",
            "DROP TYPE mood",
        ],
        [
            "CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS ''; CREATE TABLE t (a int);
             CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "DROP TRIGGER x ON public.t",
            "DROP FUNCTION f()",
        ],
        [
            "CREATE TRIGGER x BEFORE INSERT ON legacy FOR EACH ROW EXECUTE FUNCTION f();
             CREATE TEMP TABLE legacy (a int)",
            "DROP TABLE legacy",
            "DROP TRIGGER x ON legacy",
        ],
    ] {
        assert!(
            check_on(Postgres, &scripts(&migrations)).is_ok(),
            "{migrations:?}: {:?}",
            check_on(Postgres, &scripts(&migrations)).err()
        );
    }
}
