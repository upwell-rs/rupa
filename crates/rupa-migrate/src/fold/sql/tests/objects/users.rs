//! A type or function that something still uses, which PostgreSQL drops with
//! `CASCADE` alone.

use super::{assert_refused, assert_runs};
use crate::Engine::Postgres;

/// Makes the type `mood` and the functions `f` and `next_n`.
const MADE: &str = "CREATE TYPE mood AS ENUM ('a', 'b');
    CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END';
    CREATE FUNCTION next_n() RETURNS int LANGUAGE sql AS 'SELECT 1'";

/// What uses something of [`MADE`], as an error names it, and the drop that it
/// refuses.
const USES: [(&str, &str, &str); 11] = [
    (
        "CREATE TABLE t (m mood)",
        "column `m` of table `t`",
        "TYPE mood",
    ),
    (
        "CREATE TABLE t (m text DEFAULT 'a'::mood)",
        "column `m` of table `t`",
        "TYPE mood",
    ),
    (
        "CREATE TABLE t (m text, CONSTRAINT known CHECK (m::mood = CAST('a' AS mood)))",
        "constraint `known` of table `t`",
        "TYPE mood",
    ),
    (
        "CREATE FUNCTION g(mood[]) RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "function `g(mood[])`",
        "TYPE mood",
    ),
    (
        "CREATE FUNCTION g() RETURNS SETOF mood LANGUAGE sql AS 'SELECT NULL::mood'",
        "function `g()`",
        "TYPE mood",
    ),
    (
        "CREATE FUNCTION g(OUT mood) LANGUAGE sql AS 'SELECT NULL::mood'",
        "function `g()`",
        "TYPE mood",
    ),
    (
        "CREATE VIEW v AS SELECT 'a'::mood AS m",
        "view `v`",
        "TYPE mood",
    ),
    (
        "CREATE TABLE t (n int); CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
        "trigger `x` on table `t`",
        "FUNCTION f()",
    ),
    (
        "CREATE TABLE t (n int DEFAULT next_n())",
        "column `n` of table `t`",
        "FUNCTION next_n",
    ),
    (
        "CREATE TABLE t (n int DEFAULT 2 * next_n ( ) )",
        "column `n` of table `t`",
        "FUNCTION next_n()",
    ),
    (
        "CREATE TABLE t (n int); ALTER TABLE t ADD CONSTRAINT more CHECK (n > next_n())",
        "constraint `more` of table `t`",
        "ROUTINE next_n()",
    ),
];

#[test]
fn what_is_used_goes_with_cascade_alone() {
    for (user, shown, dropped) in USES {
        let used = match dropped {
            "TYPE mood" => "type `mood`",
            "FUNCTION f()" => "function `f()`",
            _ => "function `next_n()`",
        };
        let drop = Box::leak(format!("DROP {dropped}").into_boxed_str());
        let cascade = Box::leak(format!("DROP {dropped} CASCADE").into_boxed_str());

        assert_refused(
            Postgres,
            &[MADE, user, drop],
            &format!("{used} is still used by {shown}"),
        );

        if let Err(refused) = super::check_on(Postgres, &super::scripts(&[MADE, user, cascade])) {
            panic!("{user}: {refused}");
        }
    }
}

#[test]
fn what_isnt_certainly_used_is_dropped() {
    for user in [
        "CREATE TABLE t (m mood); ALTER TABLE t ALTER m TYPE text",
        "CREATE TABLE t (m text DEFAULT 'mood'); CREATE VIEW mood_view AS SELECT 'mood' AS mood",
        "CREATE TABLE t (m text DEFAULT 'a'::mood); ALTER TABLE t ALTER m DROP DEFAULT",
        "CREATE FUNCTION g(mood) RETURNS int LANGUAGE sql AS 'SELECT 1'; DROP FUNCTION g(mood)",
        "CREATE FUNCTION g() RETURNS int LANGUAGE plpgsql AS 'BEGIN RETURN ''a''::mood; END'",
        "CREATE VIEW v AS SELECT 'a'::mood AS m; DROP VIEW v",
    ] {
        assert_runs(Postgres, &[MADE, user, "DROP TYPE mood"]);
    }

    for user in [
        "CREATE TABLE t (n int DEFAULT next_n()); ALTER TABLE t ALTER n SET DEFAULT 1",
        "CREATE TABLE t (n int DEFAULT next_n()); ALTER TABLE t DROP COLUMN n",
        "CREATE TABLE t (n int DEFAULT next_n()); DROP TABLE t",
        "CREATE FUNCTION g() RETURNS int LANGUAGE sql AS 'SELECT next_n()'",
    ] {
        assert_runs(Postgres, &[MADE, user, "DROP FUNCTION next_n()"]);
    }

    assert_runs(
        Postgres,
        &[
            MADE,
            "CREATE TABLE t (n int);
             CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "DROP TRIGGER x ON t; DROP FUNCTION f()",
        ],
    );
}

#[test]
fn an_expression_may_mean_what_had_a_name_before() {
    for (renamed, dropped) in [
        (
            "ALTER TYPE mood RENAME TO old; CREATE TYPE mood AS ENUM ('a')",
            "DROP TYPE mood",
        ),
        (
            "ALTER FUNCTION next_n() RENAME TO old;
             CREATE FUNCTION next_n() RETURNS int LANGUAGE sql AS 'SELECT 2'",
            "DROP FUNCTION next_n()",
        ),
    ] {
        assert_runs(
            Postgres,
            &[
                MADE,
                "CREATE TABLE t (m text DEFAULT 'a'::mood, n int DEFAULT next_n())",
                renamed,
                dropped,
            ],
        );
    }
}

#[test]
fn a_call_that_may_mean_another_function_isnt_told() {
    for made in [
        "CREATE FUNCTION uuidv7() RETURNS uuid LANGUAGE sql AS 'SELECT gen_random_uuid()';
         CREATE TABLE t (id uuid DEFAULT uuidv7())",
        "CREATE FUNCTION uuidv7(n int DEFAULT 1) RETURNS uuid LANGUAGE sql AS 'SELECT NULL';
         CREATE FUNCTION uuidv7() RETURNS uuid LANGUAGE sql AS 'SELECT NULL';
         CREATE TABLE t (id uuid DEFAULT uuidv7())",
        "CREATE FUNCTION app.uuidv7() RETURNS uuid LANGUAGE sql AS 'SELECT NULL';
         CREATE FUNCTION uuidv7() RETURNS uuid LANGUAGE sql AS 'SELECT NULL';
         CREATE TABLE t (id uuid DEFAULT app.uuidv7())",
    ] {
        assert_runs(Postgres, &[made, "DROP FUNCTION uuidv7()"]);
    }
}
