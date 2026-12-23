//! Renames: what follows the new name, and what `IF EXISTS` passes over.

use super::super::check::{check_on, scripts};
use super::super::{assert_unreadable, folded};
use super::{assert_refused, assert_runs, objects};
use crate::Engine::Postgres;

const F: &str = "CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'";

/// Checks that a check of `migrations`, all of which PostgreSQL runs, refuses
/// none.
fn assert_passes(migrations: &[&'static str]) {
    if let Err(refused) = check_on(Postgres, &scripts(migrations)) {
        panic!("{migrations:?}: {refused}");
    }
}

#[test]
fn a_rename_over_something_uncertain_frees_the_old_name() {
    assert_passes(&[
        "CREATE FUNCTION g() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "DO 'BEGIN DROP FUNCTION g(); END'",
        "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE FUNCTION h() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "ALTER FUNCTION f() RENAME TO g",
        "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
    ]);
    assert_refused(
        Postgres,
        &[
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';
             CREATE FUNCTION h() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            "ALTER FUNCTION f() RENAME TO g",
            "CREATE FUNCTION g() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        ],
        "function `g()` exists already, created by 1",
    );
}

#[test]
fn a_rename_if_it_exists_passes_over_what_is_missing() {
    for made in [
        "CREATE VIEW w AS SELECT 1 AS a; ALTER VIEW IF EXISTS v RENAME TO w",
        "CREATE VIEW v AS SELECT 1 AS a; CREATE VIEW w AS SELECT 1 AS a; DROP VIEW v;
         ALTER VIEW IF EXISTS v RENAME TO w",
        "CREATE MATERIALIZED VIEW w AS SELECT 1 AS a;
         ALTER MATERIALIZED VIEW IF EXISTS v RENAME TO w",
        "CREATE SEQUENCE w; ALTER SEQUENCE IF EXISTS v RENAME TO w",
        "CREATE TABLE w (a int); ALTER TABLE IF EXISTS v RENAME TO w",
        "CREATE TABLE t (a int); CREATE INDEX w ON t (a); ALTER INDEX IF EXISTS v RENAME TO w",
        "CREATE TABLE t (a int); CREATE INDEX v ON t (a); DROP INDEX v; CREATE INDEX w ON t (a);
         ALTER INDEX IF EXISTS v RENAME TO w",
    ] {
        assert_passes(&[made]);
        folded(made);
    }

    assert_refused(
        Postgres,
        &[
            "CREATE VIEW v AS SELECT 1 AS a; CREATE VIEW w AS SELECT 1 AS a",
            "ALTER VIEW IF EXISTS v RENAME TO w",
        ],
        "view `w` exists already, created by 1",
    );
}

#[test]
fn a_table_that_may_be_gone_passes_over_its_rename() {
    assert_passes(&[
        "CREATE TABLE t (a int)",
        "DO 'BEGIN DROP TABLE t; END'",
        "CREATE TABLE u (a int); ALTER TABLE IF EXISTS t RENAME TO u",
        "CREATE TABLE t (a int)",
    ]);
}

#[test]
fn a_missing_sequence_isnt_made_by_giving_it_away() {
    for given in [
        "ALTER SEQUENCE IF EXISTS s OWNED BY NONE",
        "CREATE SEQUENCE s; DROP SEQUENCE s; ALTER SEQUENCE IF EXISTS s OWNED BY NONE",
        "CREATE TABLE t (a int); DROP TABLE t; ALTER SEQUENCE IF EXISTS s OWNED BY t.a",
    ] {
        assert_passes(&[given, "CREATE SEQUENCE s"]);
        folded(given);
    }
}

#[test]
fn a_procedure_can_get_the_name_of_one_that_takes_more() {
    const MADE: &str = "CREATE PROCEDURE q(int, text) LANGUAGE sql AS 'SELECT 1';
        CREATE PROCEDURE p(int, OUT text) LANGUAGE sql AS 'SELECT ''a'''";

    let renamed = "ALTER PROCEDURE p(int, OUT text) RENAME TO q";

    assert_runs(Postgres, &[MADE, renamed]);
    assert_eq!(
        objects(Postgres, &[MADE, renamed]),
        ["procedure `q(integer)`", "procedure `q(integer, text)`"]
    );
}

#[test]
fn a_trigger_follows_only_its_own_function() {
    const TRIGGER: &str = "CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1';
        CREATE TABLE t (a int);
        CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f();
        ALTER FUNCTION f(int) RENAME TO g";

    assert_runs(
        Postgres,
        &[
            F,
            TRIGGER,
            "CREATE FUNCTION g() RETURNS int LANGUAGE sql AS 'SELECT 1'; DROP FUNCTION g()",
        ],
    );
    assert_refused(
        Postgres,
        &[F, TRIGGER, "DROP FUNCTION f()"],
        "function `f()` is still used by trigger `x` on table `t`",
    );
    assert_eq!(
        objects(Postgres, &[F, TRIGGER, "DROP FUNCTION g(int) CASCADE"]),
        ["function `f()`", "trigger `x` on table `t`"]
    );
}

#[test]
fn a_call_of_an_overloaded_function_may_follow_either() {
    const MADE: &str = "CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1';
        CREATE FUNCTION f(text) RETURNS int LANGUAGE sql AS 'SELECT 1';
        CREATE VIEW v AS SELECT f('a') AS a;
        ALTER FUNCTION f(int) RENAME TO g";

    assert_unreadable(&[MADE, "DROP FUNCTION g(int) CASCADE"]);
    assert_unreadable(&[MADE, "DROP FUNCTION f(text) CASCADE"]);
}
