//! Events, functions of libraries and triggers of MySQL.

use super::super::check::{check_on, scripts};
use super::super::fold_on;
use super::{assert_refused, assert_runs, objects};
use crate::Engine::MySql;

/// Checks that MySQL's `migrations` leave `left` behind, and that a check
/// refuses none.
fn assert_left(migrations: &[&'static str], left: &[&str]) {
    assert_eq!(objects(MySql, migrations), left, "{migrations:?}");

    if let Err(refused) = check_on(MySql, &scripts(migrations)) {
        panic!("{migrations:?}: {refused}");
    }
}

#[test]
fn an_event_that_ends_may_be_gone() {
    const AGAIN: &str = "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO DELETE FROM t";

    for made in [
        "CREATE EVENT e ON SCHEDULE AT '2099-01-01' DO DELETE FROM t",
        "CREATE EVENT e ON SCHEDULE EVERY 1 DAY STARTS '2020-01-01' ENDS '2099-01-01'
            ON COMPLETION NOT PRESERVE DO DELETE FROM t",
        "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO DELETE FROM t;
         ALTER EVENT e ON SCHEDULE AT '2099-01-01'",
        "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO DELETE FROM t;
         ALTER EVENT e ON SCHEDULE EVERY 1 DAY ENDS '2099-01-01' DISABLE",
        "CREATE EVENT e ON SCHEDULE AT '2099-01-01' ON COMPLETION PRESERVE DO DELETE FROM t;
         ALTER EVENT e ON COMPLETION NOT PRESERVE",
        "CREATE EVENT d ON SCHEDULE EVERY 1 DAY DO DELETE FROM t;
         ALTER EVENT d ON SCHEDULE AT '2099-01-01' RENAME TO e",
    ] {
        assert_left(&[made], &[]);
        assert_left(&[made, AGAIN], &["event `e`"]);
    }
}

#[test]
fn an_event_that_lasts_from_now_on_is_there() {
    const MADE: &str = "CREATE EVENT e ON SCHEDULE AT '2099-01-01' DO DELETE FROM t";

    for (changed, name) in [
        ("ALTER EVENT e ON SCHEDULE EVERY 1 DAY", "e"),
        ("ALTER EVENT e ON COMPLETION PRESERVE", "e"),
        ("ALTER EVENT e ON SCHEDULE EVERY 1 DAY RENAME TO f", "f"),
        (
            "ALTER EVENT e ON COMPLETION PRESERVE; ALTER EVENT e ON SCHEDULE AT '2098-01-01'",
            "e",
        ),
    ] {
        let left = format!("event `{name}`");

        assert_left(&[MADE, changed], &[&left]);
        assert_refused(
            MySql,
            &[
                MADE,
                changed,
                format!("CREATE EVENT {name} ON SCHEDULE EVERY 1 DAY DO DELETE FROM t").leak(),
            ],
            &format!("{left} exists already, created by 1"),
        );
    }
}

#[test]
fn a_function_of_a_library_isnt_one_of_the_schema() {
    const LOADED: &str = "CREATE FUNCTION f RETURNS STRING SONAME 'f.so'";
    const ADDED: &str = "CREATE AGGREGATE FUNCTION IF NOT EXISTS f RETURNS INTEGER SONAME 'f.so'";
    const STORED: &str = "CREATE FUNCTION f () RETURNS INT DETERMINISTIC RETURN 1";
    const DROPPED: &str = "DROP FUNCTION f";

    assert_left(&[LOADED], &[]);
    assert_left(&[ADDED, ADDED], &[]);
    assert_runs(MySql, &[LOADED, DROPPED, LOADED, DROPPED]);
    assert_runs(MySql, &[STORED, DROPPED, LOADED, DROPPED]);
    assert_left(&[LOADED, STORED, DROPPED], &["function `f`"]);
    assert_left(&[LOADED, STORED, DROPPED, DROPPED], &[]);
    assert_refused(
        MySql,
        &[LOADED, LOADED],
        "function `f` exists already, created by 1",
    );
}

#[test]
fn a_function_of_a_library_that_may_be_gone_leaves_either() {
    const MADE: &str = "CREATE FUNCTION f () RETURNS INT DETERMINISTIC RETURN 1;
        CREATE FUNCTION f RETURNS STRING SONAME 'f.so'";

    for last in [
        "DROP FUNCTION f",
        "CREATE FUNCTION f () RETURNS INT DETERMINISTIC RETURN 1",
        "CREATE FUNCTION f RETURNS STRING SONAME 'f.so'",
    ] {
        let run = scripts(&[MADE, "CALL setup()", "DROP FUNCTION f", last]);

        assert!(check_on(MySql, &run).is_ok(), "{last}");
    }
}

#[test]
fn a_trigger_is_kept_on_its_table_however_that_is_written() {
    const MADE: &str = "CREATE TABLE t (a INT);
        CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1";

    for table in ["test.t", "T"] {
        let again = format!(
            "CREATE TRIGGER IF NOT EXISTS x BEFORE INSERT ON {table} FOR EACH ROW SET NEW.a = 1"
        );

        assert!(
            check_on(MySql, &scripts(&[MADE, again.leak()])).is_ok(),
            "{table}"
        );
    }

    let other = "CREATE TABLE u (a INT);
        CREATE TRIGGER IF NOT EXISTS x BEFORE INSERT ON u FOR EACH ROW SET NEW.a = 1";

    assert_refused(
        MySql,
        &[MADE, other],
        "trigger `x` on table `t` exists already, created by 1",
    );
    assert!(fold_on(MySql, &[MADE, MADE]).is_err());
}
