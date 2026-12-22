//! What rupa can't read, or knows to fail, rather than guess at.

use super::*;

const T: &str = "CREATE TABLE t (a INT, b VARCHAR(20), c TEXT, KEY k (a, b))";

#[test]
fn what_isnt_known_from_the_text_cant_be_read() {
    assert_unreadable(
        T,
        &[
            "CREATE TABLE u AS SELECT * FROM t",
            "CREATE TABLE u SELECT a FROM t",
            "CREATE TABLE u (x INT) SELECT a FROM t",
            "CREATE TABLE u (x INT) ENGINE=InnoDB AS TABLE t",
            "CREATE TABLE u (x INT) PARTITION BY HASH (x) SELECT a FROM t",
            "CREATE TABLE u (x INT) ENGINE=MyISAM",
            "CREATE TABLE u (x INT) DEFAULT CHARSET=binary",
            "CREATE TABLE u (x INT REFERENCES t (a))",
            "CREATE TABLE u (x INT) SOMETHING=NEW",
            "CREATE TABLE other.u (x INT)",
            "CREATE TABLE u (x INT AFTER y)",
            "ALTER TABLE other.t ADD x INT",
            "ALTER TABLE t DO SOMETHING",
            "ALTER TABLE t CONVERT TO CHARACTER SET utf8mb4",
            "ALTER TABLE t ADD PRIMARY KEY (a DESC)",
            "ALTER TABLE t ADD PRIMARY KEY (b(5))",
            "ALTER TABLE t DROP COLUMN b, ADD COLUMN b INT",
            "ALTER TABLE t ENGINE=MEMORY",
            "ALTER TABLE t ADD KEY k2 (a) NEW_OPTION 3",
            "DROP DATABASE test",
            "CALL cleanup()",
            "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO DROP TABLE t",
            "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO CALL cleanup()",
            "CREATE TABLE IF NOT EXISTS v (x INT); FROBNICATE t",
        ],
    );
}

#[test]
fn a_table_made_over_a_view_cant_be_read() {
    assert_unreadable(
        &format!("{T};\nCREATE VIEW v AS SELECT 1"),
        &[
            "CREATE TABLE IF NOT EXISTS v (x INT)",
            "CREATE TABLE u LIKE v",
        ],
    );
}

#[test]
fn what_changes_no_schema_is_passed_over() {
    let expected = folded(T);

    for sql in [
        "INSERT INTO t VALUES (1, 'x;y', \"z\")",
        "UPDATE t SET a = 1",
        "DELETE FROM t WHERE b = 'x'",
        "REPLACE INTO t (a) VALUES (1)",
        "WITH x AS (SELECT 1) SELECT * FROM x",
        "(SELECT 1) UNION (SELECT 2)",
        "TRUNCATE t",
        "GRANT SELECT ON t TO someone",
        "CREATE DEFINER=`root`@`localhost` TRIGGER x BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1",
        "CREATE DEFINER = CURRENT_USER() FUNCTION f () RETURNS INT DETERMINISTIC RETURN 1",
        "CREATE PROCEDURE p () DROP TABLE t",
        "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO DELETE FROM t",
        "ALTER EVENT e DISABLE",
        "CREATE USER someone",
        "RENAME USER a TO b",
        "DROP TRIGGER IF EXISTS x",
        "ALTER TABLE t ENGINE=InnoDB, AUTO_INCREMENT 5, ALGORITHM=COPY, LOCK=SHARED",
        "ALTER TABLE t ALTER INDEX k INVISIBLE, FORCE, ORDER BY a",
        "ALTER TABLE t DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_bin",
        "CREATE VIEW v AS SELECT 1; ALTER VIEW v AS SELECT 2; RENAME TABLE v TO w; DROP VIEW w",
        "CREATE TEMPORARY TABLE t AS SELECT 1; ALTER TABLE t ADD x INT; DROP TABLE t",
        "CREATE TEMPORARY TABLE t (x INT); CREATE INDEX i ON t (x); ALTER TABLE t RENAME u; DROP TEMPORARY TABLE u",
    ] {
        assert_eq!(folded(&format!("{T};\n{sql}")), expected, "{sql}");
    }
}

#[test]
fn a_temporary_table_hides_the_one_it_is_named_after() {
    let schema = folded(&format!(
        "{T};\nCREATE TEMPORARY TABLE t (x INT);\nALTER TABLE t DROP COLUMN x, ADD z INT;\n\
         RENAME TABLE t TO u;\nALTER TABLE t ADD y INT;\nCREATE TABLE t (own INT)"
    ));

    assert_eq!(columns(&schema, "u"), ["a", "b", "c"]);
    assert_eq!(columns(&schema, "t"), ["own"]);
}

#[test]
fn text_already_as_long_as_it_gets_can_change_its_characters() {
    let schema = folded(
        "CREATE TABLE t (a VARCHAR(9), b LONGTEXT);\nALTER TABLE t CONVERT TO CHARACTER SET utf8mb4 COLLATE utf8mb4_bin",
    );

    assert_eq!(table(&schema, "t").columns[1].declared, "longtext");
}

#[test]
fn a_statement_the_server_refuses_is_refused() {
    let exists = [
        "CREATE TABLE t (x INT)",
        "ALTER TABLE t ADD A INT",
        "ALTER TABLE t ADD KEY K (a)",
        "ALTER TABLE t RENAME COLUMN a TO b",
    ];
    let unknown = [
        "ALTER TABLE t MODIFY z INT",
        "ALTER TABLE t ADD d INT AFTER z",
        "ALTER TABLE t DROP INDEX a",
        "ALTER TABLE t ADD KEY (z)",
        "ALTER TABLE t DROP PRIMARY KEY",
    ];
    let refused = |sql: &str| *refusal(&format!("{T};\n{sql}")).kind;

    for sql in exists {
        let refused = refused(sql);

        assert!(
            matches!(refused, FoldErrorKind::Exists { .. }),
            "{sql}: {refused:?}"
        );
    }

    for sql in unknown {
        let refused = refused(sql);

        assert!(
            matches!(refused, FoldErrorKind::Unknown { .. }),
            "{sql}: {refused:?}"
        );
    }
}
