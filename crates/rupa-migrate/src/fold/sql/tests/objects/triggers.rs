//! Triggers, whose names belong to a table on PostgreSQL and to the database
//! on MySQL and SQLite, and which go with their table everywhere.

use super::{assert_refused, assert_runs, objects};
use crate::Engine;

/// Makes the tables `t` and `u`, and the function a trigger of PostgreSQL
/// needs.
fn tables(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => {
            "CREATE TABLE t (a int); CREATE TABLE u (a int);
             CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'"
        }
        _ => "CREATE TABLE t (a int); CREATE TABLE u (a int)",
    }
}

/// Makes the trigger `x` on `t`, and then on `u`.
fn triggers(engine: Engine) -> [&'static str; 2] {
    match engine {
        Engine::Postgres => [
            "CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "CREATE TRIGGER x BEFORE INSERT ON u FOR EACH ROW EXECUTE FUNCTION f()",
        ],
        Engine::MySql => [
            "CREATE TRIGGER x BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1",
            "CREATE TRIGGER x BEFORE INSERT ON u FOR EACH ROW SET NEW.a = 1",
        ],
        Engine::Sqlite => [
            "CREATE TRIGGER x AFTER INSERT ON t BEGIN SELECT 1; END",
            "CREATE TRIGGER x AFTER INSERT ON u BEGIN SELECT 1; END",
        ],
    }
}

#[test]
fn a_name_on_two_tables_is_two_triggers_on_postgresql_alone() {
    for engine in super::ENGINES {
        let [on_t, on_u] = triggers(engine);
        let migrations = [tables(engine), on_t, on_u];

        if engine == Engine::Postgres {
            assert_runs(engine, &migrations);
            assert_eq!(
                objects(engine, &migrations)[1..],
                ["trigger `x` on table `t`", "trigger `x` on table `u`"]
            );
        } else {
            assert_refused(
                engine,
                &migrations,
                "trigger `x` on table `t` exists already, created by 2",
            );
        }
    }
}

#[test]
fn if_not_exists_passes_a_name_on_another_table_on_sqlite_alone() {
    let kept = "CREATE TRIGGER IF NOT EXISTS x AFTER INSERT ON u BEGIN SELECT 1; END";
    let refused = "CREATE TRIGGER IF NOT EXISTS x BEFORE INSERT ON u FOR EACH ROW SET NEW.a = 1";
    let sqlite = Engine::Sqlite;
    let mysql = Engine::MySql;

    assert_runs(sqlite, &[tables(sqlite), triggers(sqlite)[0], kept]);
    assert_eq!(
        objects(sqlite, &[tables(sqlite), triggers(sqlite)[0], kept]),
        ["trigger `x` on table `t`"]
    );
    assert_refused(
        mysql,
        &[tables(mysql), triggers(mysql)[0], refused],
        "trigger `x` on table `t` exists already, created by 2",
    );
}

#[test]
fn a_trigger_goes_with_its_table() {
    for engine in super::ENGINES {
        let [on_t, on_u] = triggers(engine);
        let gone = [tables(engine), on_t, "DROP TABLE t"];

        assert_runs(engine, &[gone[0], gone[1], gone[2], on_u]);
        assert!(
            !objects(engine, &gone)
                .iter()
                .any(|own| own.contains("trigger")),
            "{engine:?}"
        );
    }

    for engine in [Engine::MySql, Engine::Sqlite] {
        assert_refused(
            engine,
            &[
                tables(engine),
                triggers(engine)[0],
                "DROP TABLE t",
                "DROP TRIGGER x",
            ],
            "trigger `x` on table `t` was dropped by 3",
        );
    }

    assert_refused(
        Engine::Postgres,
        &[
            tables(Engine::Postgres),
            triggers(Engine::Postgres)[0],
            "DROP TABLE t",
            "DROP TRIGGER x ON t",
        ],
        "table `t` was dropped by 3",
    );
}

#[test]
fn a_trigger_needs_its_table_and_function() {
    for engine in super::ENGINES {
        assert_refused(
            engine,
            &[tables(engine), "DROP TABLE t", triggers(engine)[0]],
            "table `t` was dropped by 2",
        );
    }

    assert_refused(
        Engine::Postgres,
        &[
            tables(Engine::Postgres),
            "DROP FUNCTION f()",
            triggers(Engine::Postgres)[0],
        ],
        "function `f()` was dropped by 2",
    );
}

#[test]
fn a_temporary_trigger_hides_the_one_of_its_name() {
    let engine = Engine::Sqlite;
    let migrations = [
        tables(engine),
        triggers(engine)[0],
        "CREATE TEMP TRIGGER x AFTER DELETE ON u BEGIN SELECT 1; END; DROP TRIGGER x",
        "DROP TRIGGER x",
    ];

    assert_eq!(
        objects(engine, &migrations[..3]),
        ["trigger `x` on table `t`"]
    );
    assert_runs(engine, &migrations);
}
