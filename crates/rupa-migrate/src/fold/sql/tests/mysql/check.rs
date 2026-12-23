//! What a check of a catalog makes of MySQL's SQL: it follows what it can
//! read, and refuses nothing the server may run.

use super::super::check::{assert_never_refused, check_on, scripts};
use super::*;

/// SQL a target may run however it came to its schema.
const SCRIPT: &str = "
    CREATE TABLE IF NOT EXISTS teams (id INT PRIMARY KEY, name VARCHAR(9) UNIQUE);
    CREATE TABLE users (id INT AUTO_INCREMENT UNIQUE, team INT, n INT, m ENUM('a', 'b'),
        CHECK (team > 0), KEY (n), FOREIGN KEY (team) REFERENCES teams (id));
    CREATE INDEX extra ON users (n, team);
    ALTER TABLE users ADD COLUMN x INT AFTER n, ADD KEY (x), ADD CHECK (x > 1);
    ALTER TABLE users RENAME INDEX x TO y, DROP CHECK users_chk_2;
    ALTER TABLE users CHANGE n x INT, CHANGE x n INT;
    ALTER TABLE users MODIFY m ENUM('a', 'b', 'c') NOT NULL FIRST, ALTER x SET DEFAULT 1;
    ALTER TABLE users DROP COLUMN x, ADD COLUMN x INT;
    ALTER TABLE users ADD KEY (x);
    ALTER TABLE users DROP INDEX x, ADD KEY x (m);
    ALTER TABLE users DROP CONSTRAINT users_ibfk_1;
    ALTER TABLE users ADD FOREIGN KEY (team) REFERENCES teams (id);
    ALTER TABLE users DROP COLUMN n;
    ALTER TABLE users ADD COLUMN n INT;
    CREATE TABLE copy LIKE users;
    RENAME TABLE users TO tmp, copy TO users, tmp TO copy;
    ALTER TABLE copy DROP FOREIGN KEY copy_ibfk_1;
    ALTER TABLE users ADD KEY team_2 (team);
    CREATE TEMPORARY TABLE teams (x INT);
    DROP TABLE teams;
    DROP TABLE copy, teams;
    CREATE TABLE teams (id INT PRIMARY KEY);
    CREATE TABLE kids (a INT, b INT, type INT, KEY fk_a (a), KEY fk_b (b));
    ALTER TABLE kids ADD CONSTRAINT fk_a FOREIGN KEY (a) REFERENCES teams (id);
    ALTER TABLE kids ADD CONSTRAINT fk_b FOREIGN KEY (a) REFERENCES teams (id), ADD KEY (a, b);
    CREATE INDEX type USING BTREE ON kids (type);
    DROP TABLE kids, teams;
    CREATE TABLE teams AS SELECT 1 AS id;
    ALTER TABLE teams ADD PRIMARY KEY (id);
    ALTER TABLE teams DROP PRIMARY KEY, CONVERT TO CHARACTER SET utf8mb4;
    ALTER TABLE users RENAME TO people, DROP INDEX x;
    CREATE VIEW users AS SELECT 1;
    DROP VIEW users;
    CREATE TABLE users (id INT);
    DROP TABLE IF EXISTS users, missing";

#[test]
fn no_run_the_server_takes_is_refused_from_any_statement_on() {
    assert_never_refused(Engine::MySql, SCRIPT, "CALL cleanup()");
}

#[test]
fn what_sql_dropped_or_made_is_followed() {
    let refused = |sql: &[&'static str]| check_on(Engine::MySql, &scripts(sql)).err();
    let create = "CREATE TABLE t (a INT, KEY (a))";

    assert!(matches!(
        refused(&[create, "DROP TABLE t", "ALTER TABLE t ADD b INT"]),
        Some(FoldErrorKind::Dropped { by: 2, .. })
    ));
    assert!(matches!(
        refused(&[create, create]),
        Some(FoldErrorKind::Exists { by: 1, .. })
    ));
    assert!(refused(&[create, "CALL cleanup()", create]).is_none());
    assert!(refused(&["DROP TABLE t", "ALTER TABLE u DROP COLUMN a"]).is_none());
}

#[test]
fn a_function_cant_change_a_table() {
    let create = "CREATE TABLE t (a INT)";

    for between in [
        "INSERT INTO t SELECT own(1)",
        "SELECT own(1)",
        "UPDATE t SET a = own(a)",
    ] {
        let twice = check_on(Engine::MySql, &scripts(&[create, between, create]));

        assert!(
            matches!(twice, Err(FoldErrorKind::Exists { by: 1, .. })),
            "{between}: {twice:?}"
        );
    }
}

#[test]
fn names_that_go_round_without_an_end_leave_a_check_uncertain() {
    let twice = "ALTER TABLE t RENAME COLUMN a TO b, RENAME COLUMN b TO c, RENAME COLUMN c TO b";
    let create = "CREATE TABLE t (a INT, b INT, c INT)";

    assert!(check_on(Engine::MySql, &scripts(&[create, twice, create])).is_ok());
    assert!(check_on(Engine::MySql, &scripts(&[twice])).is_ok());
}
