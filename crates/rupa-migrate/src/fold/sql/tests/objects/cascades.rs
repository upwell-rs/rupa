//! What `CASCADE` takes along.

use super::{assert_passes, assert_runs, objects};
use crate::Engine::Postgres;

/// Makes the table `t`, and a type and functions beside it.
const MADE: &str = "CREATE TYPE mood AS ENUM ('a');
    CREATE TABLE t (a int, b int, m mood);
    CREATE SEQUENCE s;
    CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END';
    CREATE FUNCTION g(int) RETURNS int LANGUAGE sql AS 'SELECT 1'";

/// Checks that `dropped`, after [`MADE`] and `made`, takes along exactly the
/// objects that `gone` starts to name.
fn assert_takes(made: &'static str, dropped: &'static str, gone: &[&str]) {
    let before = objects(Postgres, &[MADE, made]);
    let after = objects(Postgres, &[MADE, made, dropped]);
    let missing: Vec<_> = before
        .iter()
        .filter(|own| !after.contains(own))
        .map(String::as_str)
        .collect();

    assert_eq!(missing, gone, "{made}: {dropped}");

    assert_passes(Postgres, &[MADE, made, dropped]);
}

#[test]
fn views_go_with_what_they_read() {
    let views = "CREATE VIEW v AS SELECT a FROM t; CREATE VIEW w AS SELECT a FROM v;
        CREATE MATERIALIZED VIEW x AS SELECT w.a FROM w; CREATE VIEW y AS SELECT 1 AS a";

    assert_takes(
        views,
        "DROP VIEW v CASCADE",
        &["view `v`", "view `w`", "materialized view `x`"],
    );
    assert_takes(
        views,
        "DROP TABLE t CASCADE",
        &["view `v`", "view `w`", "materialized view `x`"],
    );
    assert_takes(
        views,
        "DROP VIEW w CASCADE",
        &["view `w`", "materialized view `x`"],
    );
}

#[test]
fn what_reads_a_column_goes_with_it() {
    assert_takes(
        "CREATE VIEW v AS SELECT a FROM t; CREATE VIEW w AS SELECT b FROM t;
         CREATE VIEW every AS SELECT * FROM t;
         CREATE TRIGGER x BEFORE UPDATE OF b ON t FOR EACH ROW EXECUTE FUNCTION f();
         CREATE TRIGGER y BEFORE UPDATE OF a ON t FOR EACH ROW EXECUTE FUNCTION f()",
        "ALTER TABLE t DROP b CASCADE",
        &["view `every`", "view `w`", "trigger `x` on table `t`"],
    );
}

#[test]
fn a_view_grouped_by_a_key_may_go_with_it() {
    let made =
        "CREATE TABLE p (id int, name text, CONSTRAINT p_pk PRIMARY KEY (id), UNIQUE (name));
        CREATE VIEW plain AS SELECT id FROM p";
    let grouped = "CREATE VIEW grouped AS SELECT id, name FROM p GROUP BY id";
    let key = "ALTER TABLE p DROP CONSTRAINT p_pk CASCADE";

    assert_takes(made, key, &[]);
    super::super::assert_unreadable(&[made, grouped, key]);
    assert_passes(Postgres, &[made, grouped, key, grouped]);
}

#[test]
fn a_view_on_a_table_no_step_made_may_go_with_a_column() {
    let view = "CREATE VIEW v AS SELECT a, count(*) FROM legacy GROUP BY a";

    for drop in [
        "ALTER TABLE legacy DROP COLUMN a CASCADE",
        "ALTER TABLE IF EXISTS legacy DROP COLUMN a CASCADE",
        "ALTER TABLE legacy DROP CONSTRAINT legacy_pkey CASCADE",
        "DROP TABLE legacy CASCADE",
        "DROP VIEW legacy CASCADE",
    ] {
        assert_passes(Postgres, &[view, drop, view]);
    }
}

#[test]
fn views_go_with_the_types_of_the_columns_they_list() {
    for from in [
        "json_to_record('{}') AS x (k mood)",
        "ROWS FROM (json_to_record('{}') AS (k mood)) x",
    ] {
        assert_takes(
            format!("CREATE VIEW x AS SELECT k FROM {from}").leak(),
            "DROP TYPE mood CASCADE",
            &["view `x`"],
        );
    }
}

#[test]
fn routines_go_with_the_types_they_take() {
    assert_takes(
        "CREATE FUNCTION h(mood) RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE FUNCTION i(int) RETURNS mood LANGUAGE sql AS 'SELECT NULL';
         CREATE PROCEDURE p(mood[]) LANGUAGE sql AS 'SELECT 1';
         CREATE FUNCTION j(int) RETURNS int LANGUAGE sql AS 'SELECT ''a''::mood'",
        "DROP TYPE mood CASCADE",
        &[
            "function `h(mood)`",
            "function `i(integer)`",
            "procedure `p(mood[])`",
        ],
    );
    assert_takes(
        "CREATE FUNCTION h(t) RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "DROP TABLE t CASCADE",
        &["function `h(t)`"],
    );
}

#[test]
fn what_calls_a_function_goes_with_it() {
    assert_takes(
        "CREATE VIEW v AS SELECT g(1) AS a;
         CREATE FUNCTION h() RETURNS int LANGUAGE sql RETURN g(1);
         CREATE FUNCTION i() RETURNS int LANGUAGE sql AS 'SELECT g(1)'",
        "DROP FUNCTION g(int) CASCADE",
        &["function `g(integer)`", "function `h()`", "view `v`"],
    );
    assert_takes(
        "CREATE TRIGGER x BEFORE UPDATE ON t FOR EACH ROW EXECUTE FUNCTION f()",
        "DROP FUNCTION f CASCADE",
        &["function `f()`", "trigger `x` on table `t`"],
    );
}

#[test]
fn a_schema_takes_all_it_holds() {
    assert_takes(
        "CREATE SCHEMA app; CREATE VIEW app.v AS SELECT 1 AS a; CREATE SEQUENCE app.n;
         CREATE FUNCTION app.h() RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE VIEW w AS SELECT a FROM app.v; CREATE VIEW x AS SELECT 1 AS a",
        "DROP SCHEMA app CASCADE",
        &[
            "schema `app`",
            "function `app.h()`",
            "sequence `app.n`",
            "view `w`",
            "view `app.v`",
        ],
    );
}

#[test]
fn what_is_made_again_is_no_obstacle() {
    assert_runs(
        Postgres,
        &[
            MADE,
            "CREATE VIEW v AS SELECT a FROM t; CREATE VIEW w AS SELECT a FROM v",
            "DROP VIEW v CASCADE",
            "CREATE VIEW w AS SELECT 1 AS a; CREATE VIEW v AS SELECT 1 AS a",
        ],
    );
}

#[test]
fn a_trigger_stays_without_a_namesake_of_its_function() {
    assert_takes(
        "CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE TRIGGER x BEFORE UPDATE ON t FOR EACH ROW EXECUTE FUNCTION f()",
        "DROP FUNCTION f(int) CASCADE",
        &["function `f(integer)`"],
    );
}

#[test]
fn a_string_is_only_a_name_where_one_goes() {
    const SCHEMA: &str = "CREATE SCHEMA app; CREATE SEQUENCE s;
        CREATE FUNCTION of_name(regclass) RETURNS int LANGUAGE sql AS 'SELECT 1'";

    let defaults = |value: &str| {
        format!("CREATE TABLE d (a text DEFAULT {value}, CHECK (a IN ('app', 's')))").leak()
    };

    for (value, dropped) in [
        ("'app'", "DROP SCHEMA app CASCADE"),
        ("'app'", "ALTER SCHEMA app RENAME TO b"),
        ("'s'", "DROP SEQUENCE s CASCADE"),
        ("upper('s')", "DROP SEQUENCE s CASCADE"),
    ] {
        objects(Postgres, &[SCHEMA, defaults(value), dropped]);
    }

    for (value, dropped) in [
        ("nextval('app.s')", "DROP SCHEMA app CASCADE"),
        ("nextval('s')", "DROP SEQUENCE s CASCADE"),
        ("of_name('s')", "DROP SEQUENCE s CASCADE"),
        ("'s'::regclass", "DROP SEQUENCE s CASCADE"),
    ] {
        super::super::assert_unreadable(&[SCHEMA, defaults(value), dropped]);
    }
}

#[test]
fn a_string_in_a_view_is_only_a_name_where_one_goes() {
    const SCHEMA: &str = "CREATE SEQUENCE s;
        CREATE FUNCTION f(int, regclass) RETURNS int LANGUAGE sql AS 'SELECT 1'";
    const DROPPED: &str = "DROP SEQUENCE s CASCADE";

    let view = |value: &str| format!("CREATE VIEW v AS SELECT {value} AS a").leak();

    for value in [
        "nextval('s')",
        "nextval(('s')::regclass)",
        "nextval($x$s$x$)",
        "f(1, 's')",
        "f(1, ('s'))",
        "regclass 's'",
        "pg_catalog.regclass 's'",
        "CAST(('s') AS regclass)",
        "ARRAY['s']::regclass[]",
        "coalesce('s', 1::regclass)",
        "CASE WHEN true THEN 's' ELSE 1::regclass END",
    ] {
        super::super::assert_unreadable(&[SCHEMA, view(value), DROPPED]);
    }

    for value in ["'s'", "upper('s')", "'s'::text", "'s'::text::regclass"] {
        let left = objects(Postgres, &[SCHEMA, view(value), DROPPED]);

        assert!(
            left.iter().any(|own| own == "view `v`"),
            "{value}: {left:?}"
        );
    }
}

#[test]
fn a_string_in_a_body_is_only_a_name_where_one_goes() {
    const DROPPED: &str = "DROP SEQUENCE s CASCADE";

    for (body, unreadable) in [
        ("(k = 's')", false),
        ("(k IN ('s'))", false),
        ("((k = 's') AND (upper('s') = k))", false),
        ("(nextval('s') = 1)", true),
    ] {
        let made = format!(
            "CREATE SEQUENCE s; CREATE FUNCTION f(k text) RETURNS bool LANGUAGE sql RETURN {body}"
        )
        .leak();

        if unreadable {
            super::super::assert_unreadable(&[made, DROPPED]);
        } else {
            assert_eq!(objects(Postgres, &[made, DROPPED]), ["function `f(text)`"]);
        }
    }
}

#[test]
fn a_view_may_use_an_operator_that_goes_with_its_function() {
    const FUNCTION: &str =
        "CREATE FUNCTION same(mood, mood) RETURNS bool LANGUAGE sql AS 'SELECT true'";
    const DROPPED: &str = "DROP FUNCTION same(mood, mood) CASCADE";

    for used in [
        "CREATE OPERATOR === (FUNCTION = same, LEFTARG = mood, RIGHTARG = mood)",
        "CREATE CAST (mood AS int) WITH FUNCTION same(mood, mood)",
    ] {
        super::super::assert_unreadable(&[
            MADE,
            FUNCTION,
            used,
            "CREATE VIEW v AS SELECT m === m AS a FROM t",
            DROPPED,
        ]);
    }

    let other = "CREATE OPERATOR === (FUNCTION = int4eq, LEFTARG = int, RIGHTARG = int)";

    objects(Postgres, &[MADE, FUNCTION, other, DROPPED]);
}
