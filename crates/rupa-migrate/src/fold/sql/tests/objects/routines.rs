//! Functions, procedures and aggregates of PostgreSQL, which are told apart by
//! what they take.

use super::{assert_refused, assert_runs, objects};
use crate::Engine::Postgres;

/// Makes two functions called `f`.
const OVERLOADED: &str = "CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1';
    CREATE FUNCTION f(a text, b int DEFAULT 1) RETURNS int LANGUAGE sql AS 'SELECT 1'";

#[test]
fn overloads_are_kept_apart() {
    assert_eq!(
        objects(Postgres, &[OVERLOADED, "DROP FUNCTION f(x int4)"]),
        ["function `f(text, integer)`"]
    );
    assert_refused(
        Postgres,
        &[OVERLOADED, "DROP FUNCTION f(int)", "DROP FUNCTION f(int)"],
        "function `f(integer)` was dropped by 2",
    );
    assert_refused(
        Postgres,
        &[
            OVERLOADED,
            "CREATE FUNCTION f(text, integer) RETURNS text LANGUAGE sql AS 'SELECT 1'",
        ],
        "function `f(text, integer)` exists already, created by 1",
    );
}

#[test]
fn a_drop_without_arguments_takes_the_only_one() {
    let one = [OVERLOADED, "DROP FUNCTION f(int)", "DROP FUNCTION f"];
    let again = [one[0], one[1], one[2], "DROP FUNCTION f(text, int)"];

    assert_runs(Postgres, &one);
    assert_eq!(objects(Postgres, &one), [""; 0]);
    assert_refused(
        Postgres,
        &again,
        "function `f(text, integer)` was dropped by 3",
    );
}

#[test]
fn a_type_is_the_same_however_it_is_written() {
    for (made, dropped) in [
        ("int, bigint, smallint", "int4, int8, int2"),
        (
            "varchar(20), char(3), bpchar",
            "character varying, character, char",
        ),
        ("numeric(3, 1), dec", "numeric, decimal(9)"),
        (
            "timestamp(3) with time zone, time",
            "timestamptz, time without time zone",
        ),
        ("float, real, bool", "double precision, float4, boolean"),
        ("int[], text ARRAY", "integer[][], text[3]"),
        ("bit varying(3), interval day", "varbit, interval"),
        (
            "IN a int, INOUT b text, OUT c int, VARIADIC d int[]",
            "int, text, int[]",
        ),
        ("a mood, \"T\", app.kind[]", "mood, \"T\", app.kind[]"),
        ("t, t.x%TYPE", "t, text"),
    ] {
        let create =
            format!("CREATE FUNCTION f({made}) RETURNS record LANGUAGE sql AS 'SELECT 1, 2'");
        let schema = super::super::folded(&format!(
            "CREATE TYPE mood AS ENUM ('a'); CREATE TYPE \"T\" AS (a int); CREATE SCHEMA app;
             CREATE TYPE app.kind AS (a int); CREATE TABLE t (x varchar(3), y text);
             ALTER TABLE t ALTER x TYPE text;
             {create}; DROP FUNCTION f({dropped})"
        ));

        assert_eq!(schema.objects.len(), 1, "{made}: {:?}", schema.objects);
    }
}

#[test]
fn a_procedure_is_also_named_by_what_it_gives() {
    let create = "CREATE PROCEDURE p(a int, OUT b text) LANGUAGE sql AS 'SELECT 1'";

    for drop in [
        "DROP PROCEDURE p(int)",
        "DROP PROCEDURE p(int, text)",
        "DROP PROCEDURE p(int, OUT text)",
        "DROP ROUTINE p(int)",
        "DROP PROCEDURE p",
    ] {
        assert_runs(Postgres, &[create, drop]);
        assert_eq!(objects(Postgres, &[create, drop]), [""; 0], "{drop}");
    }

    assert_eq!(
        objects(
            Postgres,
            &[
                create,
                "CREATE PROCEDURE p(int, text) LANGUAGE sql AS 'SELECT 1'"
            ]
        ),
        ["procedure `p(integer)`", "procedure `p(integer, text)`"]
    );
}

#[test]
fn all_routines_share_their_names() {
    let function = "CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1'";

    for other in [
        "CREATE PROCEDURE f(int) LANGUAGE sql AS 'SELECT 1'",
        "CREATE OR REPLACE PROCEDURE f(int, OUT int) LANGUAGE sql AS 'SELECT 1'",
        "CREATE AGGREGATE f(int) (SFUNC = int4pl, STYPE = int)",
    ] {
        assert_refused(
            Postgres,
            &[function, other],
            "function `f(integer)` exists already, created by 1",
        );
    }
}

#[test]
fn an_argument_follows_its_type() {
    assert_eq!(
        objects(
            Postgres,
            &[
                "CREATE SCHEMA app; CREATE TYPE mood AS ENUM ('a'); CREATE TABLE t (a int);
                 CREATE VIEW v AS SELECT 1 AS a;
                 CREATE FUNCTION f(mood, t[], v) RETURNS int LANGUAGE sql AS 'SELECT 1'",
                "ALTER TYPE mood RENAME TO feeling; ALTER TABLE t SET SCHEMA app;
                 ALTER VIEW v RENAME TO w",
            ]
        ),
        [
            "schema `app`",
            "function `f(feeling, app.t[], w)`",
            "view `w`",
        ]
    );
}

#[test]
fn a_routine_takes_no_type_that_is_gone() {
    assert_refused(
        Postgres,
        &[
            "CREATE TYPE mood AS ENUM ('a')",
            "DROP TYPE mood",
            "CREATE FUNCTION f(mood) RETURNS int LANGUAGE sql AS 'SELECT 1'",
        ],
        "type `mood` was dropped by 2",
    );
}

#[test]
fn a_function_mysql_has_takes_any_arguments() {
    let create = "CREATE FUNCTION f (a INT) RETURNS INT DETERMINISTIC RETURN 1";

    assert_refused(
        crate::Engine::MySql,
        &[
            create,
            "CREATE FUNCTION F () RETURNS INT DETERMINISTIC RETURN 1",
        ],
        "function `f` exists already, created by 1",
    );
    assert_runs(
        crate::Engine::MySql,
        &[create, "CREATE PROCEDURE f () SELECT 1"],
    );
}
