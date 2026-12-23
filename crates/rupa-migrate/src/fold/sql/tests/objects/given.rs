//! What PostgreSQL has from the start, how it spells the types of arguments,
//! and names written with the schema they have anyway.

use super::super::check::{check_on, scripts};
use super::super::{assert_unreadable, fold_on};
use super::{assert_refused, assert_runs, objects};
use crate::Engine::{Postgres, Sqlite};

#[test]
fn what_every_database_has_isnt_listed() {
    assert!(
        objects(
            Postgres,
            &["CREATE EXTENSION IF NOT EXISTS plpgsql; CREATE SCHEMA IF NOT EXISTS public"],
        )
        .is_empty()
    );
    assert_runs(
        Postgres,
        &["DROP EXTENSION IF EXISTS plpgsql; CREATE EXTENSION plpgsql; DROP EXTENSION plpgsql"],
    );
}

#[test]
fn a_language_without_a_handler_is_an_extension() {
    assert_eq!(
        objects(
            Postgres,
            &["CREATE OR REPLACE LANGUAGE plpgsql; CREATE TRUSTED LANGUAGE plperl"]
        ),
        ["extension `plperl`"]
    );
    assert_refused(
        Postgres,
        &["CREATE LANGUAGE plperl", "CREATE EXTENSION plperl"],
        "extension `plperl` exists already, created by 1",
    );
    assert_unreadable(&[
        "CREATE FUNCTION h() RETURNS language_handler LANGUAGE c AS 'h', 'h';
         CREATE LANGUAGE l HANDLER h;
         CREATE FUNCTION f() RETURNS int LANGUAGE l AS 'x'",
        "DROP FUNCTION h() CASCADE",
    ]);
}

#[test]
fn the_schema_public_can_be_made_again() {
    for changed in ["ALTER SCHEMA public OWNER TO me", "DROP SCHEMA public"] {
        for dropped in ["DROP SCHEMA public", "DROP SCHEMA public CASCADE"] {
            assert!(
                fold_on(Postgres, &[dropped, "CREATE SCHEMA public", changed]).is_ok(),
                "{dropped}; {changed}"
            );
        }
    }
}

#[test]
fn a_schema_can_become_public() {
    let moved = [
        "CREATE SCHEMA app; CREATE FUNCTION app.f() RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE VIEW app.v AS SELECT app.f() AS a",
        "DROP SCHEMA public; ALTER SCHEMA app RENAME TO public",
    ];

    assert_eq!(objects(Postgres, &moved), ["function `f()`", "view `v`"]);
    assert!(objects(Postgres, &[moved[0], moved[1], "DROP FUNCTION f() CASCADE"]).is_empty());
}

#[test]
fn the_schema_public_can_get_another_name() {
    const RENAMED: &str = "ALTER SCHEMA public RENAME TO legacy";

    assert_eq!(objects(Postgres, &[RENAMED]), ["schema `legacy`"]);
    assert_eq!(
        objects(Postgres, &[RENAMED, "CREATE SCHEMA public"]),
        ["schema `legacy`"]
    );

    for made in [
        "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "CREATE VIEW v AS SELECT 1 AS a",
        "CREATE SEQUENCE s",
        "CREATE EXTENSION hstore",
    ] {
        assert_unreadable(&[made, RENAMED]);
    }
}

#[test]
fn an_extension_goes_with_the_schema_it_is_in() {
    const MADE: &str = "CREATE SCHEMA app; CREATE EXTENSION hstore SCHEMA public";

    for (moved, dropped, left) in [
        ("SELECT 1", "public", &["schema `app`"][..]),
        ("SELECT 1", "app", &["extension `hstore`"]),
        (
            "ALTER EXTENSION hstore SET SCHEMA app",
            "public",
            &["schema `app`", "extension `hstore`"],
        ),
        ("ALTER EXTENSION hstore SET SCHEMA app", "app", &[]),
    ] {
        let dropped = format!("DROP SCHEMA {dropped} CASCADE").leak();

        assert_eq!(
            objects(Postgres, &[MADE, moved, dropped]),
            left,
            "{moved}; {dropped}"
        );
    }

    assert_unreadable(&["CREATE EXTENSION hstore", "DROP SCHEMA public CASCADE"]);
    assert_eq!(
        objects(
            Postgres,
            &[
                "CREATE EXTENSION hstore; CREATE SCHEMA app",
                "DROP SCHEMA app CASCADE"
            ]
        ),
        ["extension `hstore`"]
    );
}

#[test]
fn an_argument_in_another_schema_is_another() {
    const MADE: &str = "CREATE SCHEMA app; CREATE EXTENSION hstore;
        CREATE TYPE mood AS ENUM ('a'); CREATE TYPE app.mood AS ENUM ('a');
        CREATE FUNCTION f(mood) RETURNS int LANGUAGE sql AS 'SELECT 1';
        CREATE FUNCTION f(app.mood) RETURNS int LANGUAGE sql AS 'SELECT 1'";

    assert_eq!(
        objects(Postgres, &[MADE, "DROP EXTENSION hstore"]),
        [
            "schema `app`",
            "function `f(app.mood)`",
            "function `f(mood)`"
        ]
    );
}

#[test]
fn the_name_of_an_array_is_its_type() {
    const MADE: &str = "CREATE TYPE mood AS ENUM ('a'); CREATE TABLE t (a int);
        CREATE FUNCTION f(_text, _int4, pg_catalog._varchar, _mood, _t) RETURNS int
            LANGUAGE sql AS 'SELECT 1'";

    assert_eq!(
        objects(Postgres, &[MADE]),
        ["function `f(text[], integer[], character varying[], mood[], t[])`"]
    );
    assert!(
        objects(
            Postgres,
            &[
                MADE,
                "DROP FUNCTION f(text[], int[], varchar[], mood[], t[])"
            ]
        )
        .is_empty()
    );
    assert_eq!(
        objects(
            Postgres,
            &["CREATE TYPE _own AS ENUM ('a');
               CREATE FUNCTION f(_own) RETURNS int LANGUAGE sql AS 'SELECT 1'"]
        ),
        ["function `f(_own)`"]
    );
    assert_unreadable(&["CREATE FUNCTION f(_nosuch) RETURNS int LANGUAGE sql AS 'SELECT 1'"]);
}

#[test]
fn an_aggregate_repeats_what_is_variadic_once() {
    for (arguments, expected) in [
        (r#"VARIADIC "any" ORDER BY VARIADIC "any""#, r#""any""#),
        (
            r#"a int, VARIADIC b "any" ORDER BY VARIADIC "any""#,
            r#"integer, "any""#,
        ),
        ("float8 ORDER BY anyelement", "double precision, anyelement"),
    ] {
        let made = format!("CREATE AGGREGATE a({arguments}) (SFUNC = f, STYPE = internal)");

        assert_eq!(
            objects(Postgres, &[made.leak()]),
            [format!("aggregate `a({expected})`")]
        );
    }
}

#[test]
fn an_old_aggregate_names_its_argument_in_its_definition() {
    for (argument, expected) in [
        ("int", "aggregate `a(integer)`"),
        ("_text", "aggregate `a(text[])`"),
        ("'any'", "aggregate `a()`"),
    ] {
        let made = format!("CREATE AGGREGATE a (BASETYPE = {argument}, SFUNC = f, STYPE = int)");

        assert_eq!(objects(Postgres, &[made.leak()]), [expected]);
    }
}

#[test]
fn a_schema_is_called_as_its_role_unless_it_says_otherwise() {
    assert_eq!(
        objects(
            Postgres,
            &["CREATE SCHEMA AUTHORIZATION lodger; CREATE SCHEMA app AUTHORIZATION lodger"]
        ),
        ["schema `app`", "schema `lodger`"]
    );
    assert_refused(
        Postgres,
        &["CREATE SCHEMA AUTHORIZATION lodger", "CREATE SCHEMA lodger"],
        "schema `lodger` exists already, created by 1",
    );
    assert_unreadable(&["CREATE SCHEMA AUTHORIZATION CURRENT_USER"]);
}

#[test]
fn what_an_extension_takes_along_isnt_known() {
    const MADE: &str = "CREATE EXTENSION hstore;
        CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';
        ALTER FUNCTION f() DEPENDS ON EXTENSION hstore";
    const DROPPED: &str = "DROP EXTENSION hstore";

    assert_eq!(
        objects(Postgres, &[MADE]),
        ["function `f()`", "extension `hstore`"]
    );
    assert_unreadable(&[MADE, DROPPED]);
    assert!(
        check_on(
            Postgres,
            &scripts(&[
                MADE,
                DROPPED,
                "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'"
            ])
        )
        .is_ok()
    );
}

#[test]
fn a_set_of_a_columns_type_is_of_that_type() {
    const MADE: &str = "CREATE TYPE mood AS ENUM ('a'); CREATE TABLE t (m mood);
        CREATE FUNCTION f() RETURNS SETOF t.m%TYPE LANGUAGE sql AS 'SELECT m FROM t'";

    assert!(objects(Postgres, &[MADE, "DROP TYPE mood CASCADE"]).is_empty());
}

#[test]
fn a_name_with_its_schema_isnt_the_temporary_one() {
    const SQLITE: &str = "CREATE TABLE t (a int); CREATE VIEW v AS SELECT 1 AS a;
        CREATE TEMP VIEW v AS SELECT 2 AS a;
        CREATE TRIGGER x AFTER INSERT ON t BEGIN SELECT 1; END;
        CREATE TEMP TRIGGER x AFTER INSERT ON main.t BEGIN SELECT 1; END";
    const POSTGRES: &str = "CREATE VIEW v AS SELECT 1 AS a; CREATE TEMP VIEW v AS SELECT 2 AS a";

    for (made, dropped, left) in [
        (SQLITE, "DROP VIEW main.v; DROP TRIGGER main.x", &[][..]),
        (
            SQLITE,
            "DROP VIEW v; DROP TRIGGER x",
            &["view `v`", "trigger `x` on table `t`"],
        ),
        (SQLITE, "DROP VIEW v; DROP VIEW v; DROP TRIGGER main.x", &[]),
    ] {
        let script = format!("{made}; {dropped}").leak();

        assert_eq!(objects(Sqlite, &[script]), left, "{dropped}");
    }

    for (dropped, left) in [
        ("DROP VIEW public.v", &[][..]),
        ("DROP VIEW v", &["view `v`"]),
    ] {
        let script = format!("{POSTGRES}; {dropped}").leak();

        assert_eq!(objects(Postgres, &[script]), left, "{dropped}");
    }
}

#[test]
fn a_view_of_something_temporary_is_temporary() {
    const MADE: &str = "CREATE TEMP TABLE t (a int); CREATE VIEW v AS SELECT a FROM t;
        CREATE VIEW w AS SELECT a FROM v";

    assert!(objects(Postgres, &[MADE]).is_empty());
    assert_runs(Postgres, &[MADE, "CREATE VIEW v AS SELECT 1 AS a"]);
}
