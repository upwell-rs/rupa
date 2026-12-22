//! What a check doesn't refuse, since a database may run it, and what it
//! doesn't warn of.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnType, Index, IndexColumn};

use super::check::{check, scripts};
use crate::Plan;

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
