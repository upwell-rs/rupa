//! Every kind of object on each engine that has it: made, made again, renamed,
//! moved and dropped.

use super::{assert_refused, assert_runs, objects};
use crate::Engine;

/// A kind on one engine.
struct Case {
    engine: Engine,
    /// Makes what it needs.
    before: &'static str,
    /// Makes one called `a`.
    create: &'static str,
    /// The one called `a`, as an error names it.
    shown: &'static str,
    /// Drops the one called `a`.
    drop: &'static str,
    /// Each makes another of `a`, and leaves one `a`.
    again: &'static [&'static str],
    /// Each gives `a` another name or schema, and what it is then.
    moved: &'static [(&'static str, &'static str)],
}

const CASES: [Case; 19] = [
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE SCHEMA a",
        shown: "schema `a`",
        drop: "DROP SCHEMA a",
        again: &["CREATE SCHEMA IF NOT EXISTS a"],
        moved: &[("ALTER SCHEMA a RENAME TO b", "schema `b`")],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE FUNCTION a(int) RETURNS int LANGUAGE sql AS 'SELECT 1'",
        shown: "function `a(integer)`",
        drop: "DROP FUNCTION a(int)",
        again: &[
            "CREATE OR REPLACE FUNCTION a(x int4) RETURNS int LANGUAGE sql AS 'SELECT 2'",
            "DROP FUNCTION a; CREATE FUNCTION a(int) RETURNS int LANGUAGE sql AS 'SELECT 2'",
        ],
        moved: &[
            ("ALTER FUNCTION a(int) RENAME TO b", "function `b(integer)`"),
            (
                "ALTER FUNCTION a SET SCHEMA app",
                "function `app.a(integer)`",
            ),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE PROCEDURE a(int) LANGUAGE sql AS 'SELECT 1'",
        shown: "procedure `a(integer)`",
        drop: "DROP PROCEDURE a(int)",
        again: &["CREATE OR REPLACE PROCEDURE a(int) LANGUAGE sql AS 'SELECT 2'"],
        moved: &[
            (
                "ALTER PROCEDURE a(int) RENAME TO b",
                "procedure `b(integer)`",
            ),
            (
                "ALTER ROUTINE a SET SCHEMA app",
                "procedure `app.a(integer)`",
            ),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE AGGREGATE a(int) (SFUNC = int4pl, STYPE = int)",
        shown: "aggregate `a(integer)`",
        drop: "DROP AGGREGATE a(int)",
        again: &["CREATE OR REPLACE AGGREGATE a(int) (SFUNC = int4mi, STYPE = int)"],
        moved: &[
            (
                "ALTER AGGREGATE a(int) RENAME TO b",
                "aggregate `b(integer)`",
            ),
            (
                "ALTER AGGREGATE a(int) SET SCHEMA app",
                "aggregate `app.a(integer)`",
            ),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE SEQUENCE a",
        shown: "sequence `a`",
        drop: "DROP SEQUENCE a",
        again: &["CREATE SEQUENCE IF NOT EXISTS a"],
        moved: &[
            ("ALTER SEQUENCE a RENAME TO b", "sequence `b`"),
            ("ALTER SEQUENCE a SET SCHEMA app", "sequence `app.a`"),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE VIEW a AS SELECT 1 AS x",
        shown: "view `a`",
        drop: "DROP VIEW a",
        again: &["CREATE OR REPLACE VIEW a AS SELECT 2 AS x"],
        moved: &[
            ("ALTER VIEW a RENAME TO b", "view `b`"),
            ("ALTER TABLE a RENAME TO b", "view `b`"),
            ("ALTER VIEW a SET SCHEMA app", "view `app.a`"),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE MATERIALIZED VIEW a AS SELECT 1 AS x",
        shown: "materialized view `a`",
        drop: "DROP MATERIALIZED VIEW a",
        again: &["CREATE MATERIALIZED VIEW IF NOT EXISTS a AS SELECT 2 AS x"],
        moved: &[
            (
                "ALTER MATERIALIZED VIEW a RENAME TO b",
                "materialized view `b`",
            ),
            (
                "ALTER MATERIALIZED VIEW a SET SCHEMA app",
                "materialized view `app.a`",
            ),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "CREATE TABLE t (x int)",
        create: "CREATE TRIGGER a BEFORE INSERT ON t FOR EACH ROW \
                 EXECUTE FUNCTION suppress_redundant_updates_trigger()",
        shown: "trigger `a` on table `t`",
        drop: "DROP TRIGGER a ON t",
        again: &[
            "CREATE OR REPLACE TRIGGER a AFTER INSERT ON t FOR EACH ROW \
             EXECUTE FUNCTION suppress_redundant_updates_trigger()",
        ],
        moved: &[
            (
                "ALTER TRIGGER a ON t RENAME TO b",
                "trigger `b` on table `t`",
            ),
            ("ALTER TABLE t RENAME TO u", "trigger `a` on table `u`"),
            (
                "ALTER TABLE t SET SCHEMA app",
                "trigger `a` on table `app.t`",
            ),
        ],
    },
    Case {
        engine: Engine::Postgres,
        before: "SELECT 1",
        create: "CREATE EXTENSION a",
        shown: "extension `a`",
        drop: "DROP EXTENSION a",
        again: &[
            "CREATE EXTENSION IF NOT EXISTS a",
            "ALTER EXTENSION a UPDATE",
        ],
        moved: &[],
    },
    Case {
        engine: Engine::MySql,
        before: "SELECT 1",
        create: "CREATE FUNCTION a (x INT) RETURNS INT DETERMINISTIC RETURN x",
        shown: "function `a`",
        drop: "DROP FUNCTION a",
        again: &["CREATE FUNCTION IF NOT EXISTS a () RETURNS INT DETERMINISTIC RETURN 1"],
        moved: &[],
    },
    Case {
        engine: Engine::MySql,
        before: "SELECT 1",
        create: "CREATE PROCEDURE a () SELECT 1",
        shown: "procedure `a`",
        drop: "DROP PROCEDURE a",
        again: &["CREATE PROCEDURE IF NOT EXISTS a () SELECT 2"],
        moved: &[],
    },
    Case {
        engine: Engine::MySql,
        before: "SELECT 1",
        create: "CREATE VIEW a AS SELECT 1 AS x",
        shown: "view `a`",
        drop: "DROP VIEW a",
        again: &[
            "CREATE OR REPLACE VIEW a AS SELECT 2 AS x",
            "ALTER VIEW a AS SELECT 3 AS x",
        ],
        moved: &[("RENAME TABLE a TO b", "view `b`")],
    },
    Case {
        engine: Engine::MySql,
        before: "CREATE TABLE t (x INT)",
        create: "CREATE TRIGGER a BEFORE INSERT ON t FOR EACH ROW SET NEW.x = 1",
        shown: "trigger `a` on table `t`",
        drop: "DROP TRIGGER a",
        again: &["CREATE TRIGGER IF NOT EXISTS A BEFORE UPDATE ON t FOR EACH ROW SET NEW.x = 1"],
        moved: &[("RENAME TABLE t TO u", "trigger `a` on table `u`")],
    },
    Case {
        engine: Engine::MySql,
        before: "CREATE TABLE t (x INT)",
        create: "CREATE EVENT a ON SCHEDULE EVERY 1 DAY DO DELETE FROM t",
        shown: "event `a`",
        drop: "DROP EVENT a",
        again: &["CREATE EVENT IF NOT EXISTS a ON SCHEDULE EVERY 2 DAY DO DELETE FROM t"],
        moved: &[("ALTER EVENT a RENAME TO b", "event `b`")],
    },
    Case {
        engine: Engine::Sqlite,
        before: "SELECT 1",
        create: "CREATE VIEW a AS SELECT 1 AS x",
        shown: "view `a`",
        drop: "DROP VIEW a",
        again: &["CREATE VIEW IF NOT EXISTS a AS SELECT 2 AS x"],
        moved: &[],
    },
    Case {
        engine: Engine::Sqlite,
        before: "CREATE TABLE t (x INTEGER)",
        create: "CREATE TRIGGER a AFTER INSERT ON t BEGIN SELECT 1; END",
        shown: "trigger `a` on table `t`",
        drop: "DROP TRIGGER a",
        again: &["CREATE TRIGGER IF NOT EXISTS A AFTER DELETE ON t BEGIN SELECT 1; END"],
        moved: &[("ALTER TABLE t RENAME TO u", "trigger `a` on table `u`")],
    },
    Case {
        engine: Engine::Sqlite,
        before: "CREATE VIEW v AS SELECT 1 AS x",
        create: "CREATE TRIGGER a INSTEAD OF INSERT ON v BEGIN SELECT 1; END",
        shown: "trigger `a` on table `v`",
        drop: "DROP TRIGGER a",
        again: &["DROP VIEW v; CREATE VIEW v AS SELECT 1 AS x; \
                  CREATE TRIGGER a INSTEAD OF INSERT ON v BEGIN SELECT 1; END"],
        moved: &[],
    },
    Case {
        engine: Engine::Postgres,
        before: "CREATE VIEW v AS SELECT 1 AS x",
        create: "CREATE TRIGGER a INSTEAD OF INSERT ON v FOR EACH ROW \
                 EXECUTE FUNCTION suppress_redundant_updates_trigger()",
        shown: "trigger `a` on table `v`",
        drop: "DROP TRIGGER a ON v",
        again: &[],
        moved: &[("ALTER VIEW v RENAME TO w", "trigger `a` on table `w`")],
    },
    Case {
        engine: Engine::MySql,
        before: "CREATE TABLE t (x INT)",
        create: "CREATE EVENT a ON SCHEDULE AT CURRENT_TIMESTAMP ON COMPLETION PRESERVE \
                 DO DELETE FROM t",
        shown: "event `a`",
        drop: "DROP EVENT a",
        again: &["ALTER EVENT a DISABLE"],
        moved: &[],
    },
];

#[test]
fn each_is_carried_until_it_is_dropped() {
    for case in CASES {
        let listed = objects(case.engine, &[case.before, case.create]);

        assert!(
            listed.iter().any(|own| own == case.shown),
            "{listed:?}: {}",
            case.shown
        );

        for again in case.again {
            let migrations = [case.before, case.create, "SELECT 1", again];

            assert_runs(case.engine, &migrations);
            assert_eq!(objects(case.engine, &migrations), listed, "{again}");
        }

        let dropped = [case.before, case.create, "SELECT 1", case.drop];

        assert_runs(case.engine, &dropped);
        assert_eq!(
            objects(case.engine, &dropped),
            objects(case.engine, &[case.before])
        );
        assert_runs(
            case.engine,
            &[case.before, case.create, case.drop, case.create],
        );
    }
}

#[test]
fn none_is_made_twice_or_dropped_twice() {
    for case in CASES {
        assert_refused(
            case.engine,
            &[case.before, case.create, "SELECT 1", case.create],
            &format!("{} exists already, created by 2", case.shown),
        );
        assert_refused(
            case.engine,
            &[case.before, case.create, case.drop, "SELECT 1", case.drop],
            &format!("{} was dropped by 3", case.shown),
        );
    }
}

#[test]
fn each_goes_by_its_new_name_alone() {
    for case in CASES {
        for (moved, shown) in case.moved {
            let migrations = [case.before, case.create, moved];
            let listed = objects(case.engine, &migrations);

            assert_runs(case.engine, &migrations);
            assert!(listed.iter().any(|own| own == shown), "{listed:?}: {shown}");
            assert!(!listed.iter().any(|own| own == case.shown), "{listed:?}");
        }
    }
}
