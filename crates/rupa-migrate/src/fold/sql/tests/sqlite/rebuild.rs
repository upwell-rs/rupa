//! A table that is made again, since `ALTER TABLE` can't change it.

use super::*;

const TABLES: &str = "
    CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT);
    CREATE TABLE users (id INTEGER PRIMARY KEY, team INT, gone INT);
    CREATE TABLE posts (author INT REFERENCES users);
    CREATE INDEX users_team ON users (team)";

#[test]
fn creating_copying_dropping_and_renaming_changes_the_table() {
    let schema = folded(&format!(
        "{TABLES};
         PRAGMA foreign_keys = OFF;
         CREATE TABLE new_users (id INTEGER PRIMARY KEY, team INT NOT NULL REFERENCES teams, UNIQUE (team));
         INSERT INTO new_users (id, team) SELECT id, team FROM users;
         DROP TABLE users;
         ALTER TABLE new_users RENAME TO users;
         CREATE INDEX users_team ON users (team);
         PRAGMA foreign_key_check;
         PRAGMA main.foreign_keys = ON;"
    ));
    let users = table(&schema, "users");

    assert_eq!(schema.tables.len(), 3);
    assert_eq!(columns(&schema, "users"), ["id", "team"]);
    assert!(!users.columns[1].nullable);
    assert_eq!(users.uniques.len(), 1);
    assert_eq!(users.indexes[0].name, "users_team");
    assert_eq!(foreign_keys(&schema, "users"), ["team -> teams (id)"]);
    assert_eq!(foreign_keys(&schema, "posts"), ["author -> users (id)"]);
}

#[test]
fn foreign_keys_follow_a_table_that_is_renamed_first() {
    let schema = folded(&format!(
        "{TABLES};
         ALTER TABLE users RENAME TO old_users;
         CREATE TABLE users (id INTEGER PRIMARY KEY);
         INSERT INTO users SELECT id FROM old_users;
         DROP TABLE old_users"
    ));

    assert_eq!(columns(&schema, "users"), ["id"]);
    assert_eq!(foreign_keys(&schema, "posts"), ["author -> old_users ()"]);
}

#[test]
fn a_trigger_is_skipped_whole() {
    let schema = folded(
        "CREATE TABLE t (a INT, b INT);
         CREATE TEMP TRIGGER seen AFTER UPDATE ON t BEGIN SELECT 1; END;
         CREATE TRIGGER t_changed AFTER UPDATE OF a ON t WHEN new.a > 0
         BEGIN
             UPDATE t SET b = CASE WHEN a > 1 THEN CASE b WHEN 1 THEN 2 END ELSE 3 END;
             DELETE FROM t WHERE a = 0;
             SELECT 'DROP TABLE t; END;';
         END;
         ALTER TABLE t ADD c INT;
         DROP TRIGGER t_changed",
    );

    assert_eq!(columns(&schema, "t"), ["a", "b", "c"]);
    assert_eq!(schema.tables.len(), 1);
}

#[test]
fn views_and_rows_leave_the_schema_alone() {
    let schema = folded(
        "CREATE TABLE t (a INT);
         CREATE VIEW v (x) AS SELECT a FROM t;
         INSERT OR REPLACE INTO main.t VALUES (1);
         WITH x AS (SELECT name FROM sqlite_schema) SELECT * FROM x;
         INSERT INTO t SELECT count(*) FROM sqlite_master;
         UPDATE sqlite_sequence SET seq = 1 WHERE name = 't';
         PRAGMA legacy_alter_table;
         PRAGMA table_info('t');
         ANALYZE; REINDEX t; EXPLAIN DROP TABLE t; VACUUM;
         DROP VIEW v;
         CREATE TABLE v (a INT)",
    );

    assert_eq!(schema.tables.len(), 2);
}
