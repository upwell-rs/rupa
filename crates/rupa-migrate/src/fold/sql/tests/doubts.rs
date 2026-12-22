//! What a check doesn't refuse, since a database may run it, and what it
//! doesn't warn of.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnType, Index, IndexColumn};

use super::check::{check, scripts};
use crate::{FoldErrorKind, Plan};

/// An index `stats_n` on the table `stats`.
fn stats_index() -> Index {
    Index::new(
        "stats_n",
        TableRef::new("stats"),
        [IndexColumn::new("n", ColumnType::Int)],
    )
}

#[test]
fn what_the_database_may_run_is_neither_refused_nor_warned_of() {
    for sql in [
        &["CREATE TABLE users (id int PRIMARY KEY, parent int REFERENCES public.users)"][..],
        &["CREATE TABLE users (id serial); ALTER TABLE users_id_seq OWNER TO postgres"],
        &[
            "CREATE TABLE w (id int); DROP TABLE w; CREATE VIEW v AS SELECT 1 AS a",
            "ALTER TABLE v RENAME TO w; ALTER TABLE w RENAME a TO b",
        ],
        &[
            "CREATE TABLE t (a int); CREATE TEMP VIEW t AS SELECT 1 AS b",
            "ALTER TABLE t RENAME COLUMN b TO c",
        ],
        &[
            "CREATE TABLE a (id int)",
            "CREATE TEMP TABLE a (id int); DROP TABLE app.a; ALTER TABLE a ADD b int;
             DROP TABLE a",
            "ALTER TABLE a ADD b int",
        ],
    ] {
        let context = check(&scripts(sql)).unwrap_or_else(|error| panic!("{sql:?}: {error:?}"));

        assert_eq!(context.unknown, [], "{sql:?}");
    }
}

#[test]
fn a_step_on_a_view_isnt_one_on_a_dropped_table() {
    let context = check(&[
        Plan::new().sql("CREATE TABLE stats (n int); DROP TABLE stats"),
        Plan::new().sql("CREATE MATERIALIZED VIEW stats AS SELECT 1 AS n"),
        Plan::new()
            .create_index(stats_index())
            .comment_table(TableRef::new("stats"), Some("daily"))
            .drop_index(TableRef::new("stats"), "stats_n"),
        Plan::new()
            .rename_table(TableRef::new("stats"), "daily")
            .comment_table(TableRef::new("daily"), None),
    ])
    .unwrap_or_else(|error| panic!("{error:?}"));

    assert_eq!(context.unknown, []);
}

#[test]
fn a_planned_drop_takes_the_temporary_table() {
    let context = check(&[
        Plan::new().sql("CREATE TABLE users (id int)"),
        Plan::new()
            .sql("CREATE TEMP TABLE users (id int)")
            .drop_table(TableRef::new("users"))
            .sql("ALTER TABLE users ADD n int"),
    ])
    .unwrap_or_else(|error| panic!("{error:?}"));

    assert_eq!(context.tables[0].columns.len(), 2);
}

#[test]
fn what_an_unknown_name_may_have_become_isnt_gone() {
    for sql in [
        [
            "CREATE TABLE t (a int CONSTRAINT b CHECK (a > 0)); ALTER TABLE t DROP CONSTRAINT b",
            "ALTER TABLE t RENAME CONSTRAINT q TO b",
            "ALTER TABLE t DROP CONSTRAINT b",
        ],
        [
            "CREATE TABLE y (id int); DROP TABLE y",
            "ALTER TABLE IF EXISTS x RENAME TO y",
            "ALTER TABLE y ADD b int",
        ],
        [
            "CREATE TABLE t (a int); CREATE INDEX j ON t (a); DROP INDEX j",
            "ALTER INDEX IF EXISTS i RENAME TO j",
            "DROP INDEX j",
        ],
        [
            "CREATE TEMP TABLE b (id int)",
            "CREATE TABLE b (id int); DROP TABLE b; ALTER TABLE b ADD x int",
            "",
        ],
        [
            "CREATE TYPE c AS (a int, b int)",
            "ALTER TYPE c ADD ATTRIBUTE a text, DROP ATTRIBUTE a",
            "",
        ],
        [
            "CREATE DOMAIN email AS text; CREATE TABLE u (id int, mail email,
                 low text GENERATED ALWAYS AS (lower(mail)) STORED)",
            "DROP DOMAIN email CASCADE",
            "ALTER TABLE u ADD COLUMN low text",
        ],
        [
            "CREATE TABLE t (id int)",
            "DO $$ BEGIN NULL; END $$",
            "ALTER TABLE t ADD COLUMN IF NOT EXISTS x int CONSTRAINT x_uq UNIQUE
                 CONSTRAINT x_fk REFERENCES t (id);
             ALTER TABLE t ADD CONSTRAINT x_uq UNIQUE (x);
             ALTER TABLE t ADD CONSTRAINT x_fk FOREIGN KEY (x) REFERENCES t (id)",
        ],
    ] {
        if let Err(refused) = check(&scripts(&sql)) {
            panic!("{sql:?}: {refused:?}");
        }
    }
}

#[test]
fn what_the_database_may_skip_isnt_refused() {
    let gone = "CREATE TABLE teams (id int PRIMARY KEY); CREATE TYPE mood AS ENUM ('a');
         CREATE TABLE known (id int); CREATE TYPE e AS ENUM ('a', 'b');
         DO $$ BEGIN NULL; END $$; DROP TABLE teams; DROP TYPE mood;
         ALTER TYPE e RENAME VALUE 'a' TO 'z'";

    for (sql, later) in [
        (
            "CREATE TABLE IF NOT EXISTS legacy (id int, team int REFERENCES teams)",
            "ALTER TABLE legacy ADD x int; CREATE TABLE legacy (id int)",
        ),
        (
            "CREATE TABLE IF NOT EXISTS legacy (id int, m mood)",
            "ALTER TABLE legacy DROP m; DROP TABLE legacy",
        ),
        (
            "CREATE TABLE IF NOT EXISTS legacy (id int, CONSTRAINT c CHECK (id > 0),
                 CONSTRAINT c CHECK (id > 1))",
            "ALTER TABLE legacy DROP other; DROP TABLE legacy",
        ),
        (
            "ALTER TABLE known ADD COLUMN IF NOT EXISTS team int REFERENCES teams",
            "ALTER TABLE known ADD COLUMN team int; ALTER TABLE known DROP team",
        ),
        (
            "ALTER TABLE known ADD COLUMN IF NOT EXISTS m mood",
            "ALTER TABLE known DROP COLUMN m",
        ),
        (
            "ALTER TYPE e ADD VALUE IF NOT EXISTS 'c' BEFORE 'a'",
            "ALTER TYPE e RENAME VALUE 'c' TO 'd'",
        ),
    ] {
        if let Err(refused) = check(&scripts(&[gone, sql, later])) {
            panic!("{sql}: {refused:?}");
        }
    }
}

#[test]
fn a_view_takes_the_name_of_what_may_be_gone() {
    let view = "CREATE VIEW v AS SELECT 1 AS a; ALTER TABLE v RENAME a TO b; DROP VIEW v;
         CREATE VIEW v AS SELECT 1 AS a; ALTER TABLE v RENAME a TO b";
    let renamed = "CREATE VIEW w AS SELECT 1 AS a; ALTER VIEW w RENAME TO v;
         ALTER TABLE v RENAME a TO b; DROP VIEW v; CREATE VIEW w AS SELECT 1 AS a;
         ALTER VIEW w RENAME TO v; ALTER TABLE v RENAME a TO b";
    let index = "CREATE TABLE v (a int); DROP TABLE v; CREATE VIEW v AS SELECT 1 AS a;
         ALTER TABLE v RENAME a TO b";

    for (known, dropped, later) in [
        (
            "CREATE TABLE v (a int)",
            "DO $$ BEGIN DROP TABLE v; END $$",
            view,
        ),
        (
            "CREATE TABLE v (a int)",
            "DO $$ BEGIN DROP TABLE v; END $$",
            renamed,
        ),
        (
            "CREATE TABLE t (a int); CREATE INDEX v ON t (a)",
            "DO $$ BEGIN DROP INDEX v; END $$",
            index,
        ),
    ] {
        if let Err(refused) = check(&scripts(&[known, dropped, later])) {
            panic!("{later}: {refused:?}");
        }
    }
}

#[test]
fn a_cascade_may_take_what_calls_a_function() {
    for known in [
        "CREATE TABLE r (a int);
         CREATE FUNCTION g(r) RETURNS int IMMUTABLE LANGUAGE sql AS 'SELECT 1';
         CREATE TABLE t (a int, b int GENERATED ALWAYS AS (g(NULL)) STORED)",
        "CREATE TABLE r (a int);
         CREATE TABLE t (a int, b int GENERATED ALWAYS AS (g(NULL)) STORED)",
    ] {
        let checked = check(&scripts(&[
            known,
            "DROP TABLE r CASCADE",
            "ALTER TABLE t ADD b int",
        ]));

        assert!(checked.is_ok(), "{known}: {checked:?}");
    }

    for (known, dropped, later) in [
        (
            "CREATE TABLE t (m mood)",
            "DROP TYPE IF EXISTS mood CASCADE",
            "ALTER TABLE t ADD m int",
        ),
        (
            "CREATE FUNCTION g(r) RETURNS int IMMUTABLE LANGUAGE sql AS 'SELECT 1';
             CREATE TABLE t (b int GENERATED ALWAYS AS (g(NULL)) STORED)",
            "DROP TABLE IF EXISTS r CASCADE",
            "ALTER TABLE t ADD b int",
        ),
    ] {
        let checked = check(&scripts(&[known, dropped, later]));

        assert!(checked.is_ok(), "{known}: {checked:?}");
    }

    let certain = check(&scripts(&[
        "CREATE TABLE r (a int); CREATE TABLE t (a int, b text DEFAULT lower('A')::varchar(3))",
        "DROP TABLE r CASCADE",
        "ALTER TABLE t ADD b int",
    ]));

    assert!(
        matches!(certain, Err(FoldErrorKind::Exists { by: 1, .. })),
        "{certain:?}"
    );
}
