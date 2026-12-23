//! What names something that is gone, or that is there already, across several
//! migrations.

use super::{assert_refused, assert_runs};
use crate::Engine::{MySql, Postgres, Sqlite};

#[test]
fn what_uses_something_gone_names_both_migrations() {
    for (engine, migrations, expected) in [
        (
            Postgres,
            [
                "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
                "ALTER FUNCTION f() RENAME TO g",
                "DROP FUNCTION f()",
            ],
            "function `f()` was renamed to `g` by 2",
        ),
        (
            Postgres,
            [
                "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
                "DROP FUNCTION f",
                "ALTER FUNCTION f() OWNER TO someone",
            ],
            "function `f()` was dropped by 2",
        ),
        (
            Postgres,
            [
                "CREATE SCHEMA app",
                "DROP SCHEMA app",
                "CREATE TABLE app.t (a int)",
            ],
            "schema `app` was dropped by 2",
        ),
        (
            Postgres,
            [
                "CREATE SCHEMA app",
                "ALTER SCHEMA app RENAME TO old",
                "CREATE FUNCTION app.f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            ],
            "schema `app` was renamed to `old` by 2",
        ),
        (
            Postgres,
            [
                "CREATE VIEW v AS SELECT 1 AS a",
                "ALTER VIEW v RENAME TO w",
                "ALTER TABLE v RENAME a TO b",
            ],
            "view `v` was renamed to `w` by 2",
        ),
        (
            Postgres,
            [
                "CREATE SEQUENCE s",
                "DROP SEQUENCE s",
                "ALTER SEQUENCE s RESTART",
            ],
            "sequence `s` was dropped by 2",
        ),
        (
            Postgres,
            [
                "CREATE EXTENSION citext",
                "DROP EXTENSION citext",
                "ALTER EXTENSION citext UPDATE",
            ],
            "extension `citext` was dropped by 2",
        ),
        (
            MySql,
            [
                "CREATE PROCEDURE p () SELECT 1",
                "DROP PROCEDURE p",
                "ALTER PROCEDURE P COMMENT 'x'",
            ],
            "procedure `p` was dropped by 2",
        ),
        (
            MySql,
            [
                "CREATE VIEW v AS SELECT 1 AS a",
                "RENAME TABLE v TO w",
                "DROP VIEW v",
            ],
            "view `v` was renamed to `w` by 2",
        ),
        (
            Sqlite,
            [
                "CREATE VIEW v AS SELECT 1 AS a",
                "DROP VIEW v",
                "CREATE TRIGGER x INSTEAD OF INSERT ON v BEGIN SELECT 1; END",
            ],
            "view `v` was dropped by 2",
        ),
    ] {
        assert_refused(engine, &migrations, expected);
    }
}

#[test]
fn a_view_or_sequence_takes_the_name_of_a_table() {
    for engine in super::ENGINES {
        assert_refused(
            engine,
            &["CREATE TABLE t (a int)", "CREATE VIEW t AS SELECT 1 AS a"],
            "table `t` exists already, created by 1",
        );
        assert_refused(
            engine,
            &["CREATE VIEW t AS SELECT 1 AS a", "CREATE TABLE t (a int)"],
            "view `t` exists already, created by 1",
        );
    }

    for (made, again, expected) in [
        (
            "CREATE VIEW v AS SELECT 1 AS a",
            "CREATE SEQUENCE v",
            "view `v` exists already, created by 1",
        ),
        (
            "CREATE MATERIALIZED VIEW v AS SELECT 1 AS a",
            "CREATE OR REPLACE VIEW v AS SELECT 1 AS a",
            "materialized view `v` exists already, created by 1",
        ),
        (
            "CREATE TABLE t (a int); CREATE SEQUENCE s",
            "CREATE INDEX s ON t (a)",
            "sequence `s` exists already, created by 1",
        ),
        (
            "CREATE TABLE t (a int); CREATE SEQUENCE s",
            "ALTER TABLE t RENAME TO s",
            "sequence `s` exists already, created by 1",
        ),
        (
            "CREATE VIEW v AS SELECT 1 AS a; CREATE SEQUENCE s",
            "ALTER SEQUENCE s RENAME TO v",
            "view `v` exists already, created by 1",
        ),
        (
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';
             CREATE FUNCTION g() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            "ALTER FUNCTION g() RENAME TO f",
            "function `f()` exists already, created by 1",
        ),
        (
            "CREATE VIEW v AS SELECT 1 AS a",
            "CREATE TYPE v AS (a int)",
            "view `v` exists already, created by 1",
        ),
    ] {
        assert_refused(Postgres, &[made, again], expected);
    }
}

#[test]
fn what_doesnt_share_its_name_may_have_it() {
    assert_runs(
        Postgres,
        &[
            "CREATE TABLE x (a int); CREATE SCHEMA y; CREATE VIEW y AS SELECT 1 AS a",
            "CREATE FUNCTION x() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'; CREATE SCHEMA x;
             CREATE TRIGGER y BEFORE INSERT ON x FOR EACH ROW EXECUTE FUNCTION x();
             CREATE FUNCTION y() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        ],
    );
    assert_runs(
        MySql,
        &["CREATE TABLE x (a INT); CREATE VIEW y AS SELECT 1 AS a; CREATE PROCEDURE x () SELECT 1;
           CREATE FUNCTION y () RETURNS INT DETERMINISTIC RETURN 1;
           CREATE TRIGGER y BEFORE INSERT ON x FOR EACH ROW SET NEW.a = 1;
           CREATE EVENT x ON SCHEDULE EVERY 1 DAY DO DELETE FROM x"],
    );
    assert_runs(
        Sqlite,
        &["CREATE TABLE x (a INTEGER); CREATE TRIGGER x AFTER INSERT ON x BEGIN SELECT 1; END"],
    );
}

#[test]
fn what_may_be_missing_or_there_is_passed() {
    for (engine, migrations) in [
        (
            Postgres,
            [
                "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
                "DROP FUNCTION f(); DROP FUNCTION IF EXISTS f(), f(int), g; DROP SCHEMA IF EXISTS app",
            ],
        ),
        (
            Postgres,
            [
                "CREATE VIEW v AS SELECT 1 AS a; DROP VIEW v",
                "ALTER VIEW IF EXISTS v RENAME TO w; DROP VIEW IF EXISTS v; DROP SEQUENCE IF EXISTS v;
                 ALTER SEQUENCE IF EXISTS s RESTART; DROP TRIGGER IF EXISTS x ON v",
            ],
        ),
        (
            Postgres,
            [
                "CREATE SCHEMA app; DROP SCHEMA app",
                "CREATE SCHEMA app; CREATE FUNCTION app.f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            ],
        ),
        (
            MySql,
            [
                "CREATE PROCEDURE p () SELECT 1; DROP PROCEDURE p",
                "DROP PROCEDURE IF EXISTS p; DROP EVENT IF EXISTS e; DROP VIEW IF EXISTS v",
            ],
        ),
        (
            Sqlite,
            [
                "CREATE VIEW v AS SELECT 1 AS a; DROP VIEW v",
                "DROP VIEW IF EXISTS v; DROP TRIGGER IF EXISTS x; CREATE TABLE v (a int)",
            ],
        ),
    ] {
        assert_runs(engine, &migrations);
    }
}

#[test]
fn an_event_that_ends_by_itself_is_no_obstacle() {
    let once = "CREATE EVENT e ON SCHEDULE AT CURRENT_TIMESTAMP DO DO 1";

    assert_runs(MySql, &[once, once]);
    assert_runs(MySql, &[once, "DROP EVENT e"]);
}
