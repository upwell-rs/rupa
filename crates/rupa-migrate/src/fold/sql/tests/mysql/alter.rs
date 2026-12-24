//! `ALTER TABLE`, whose clauses happen at once, and renamed tables.

use super::*;
use crate::Supplied;

const T: &str =
    "CREATE TABLE t (a INT NOT NULL DEFAULT 1 COMMENT 'was a', b VARCHAR(9), c INT, KEY (b))";

/// `t` after `clauses`.
fn altered(clauses: &str) -> DatabaseSchema {
    folded(&format!("{T};\nALTER TABLE t {clauses}"))
}

#[test]
fn columns_go_where_they_are_put() {
    for (clauses, expected) in [
        ("ADD d INT", "a b c d"),
        ("ADD COLUMN d INT FIRST", "d a b c"),
        ("ADD d INT AFTER a, ADD e INT AFTER d", "a d e b c"),
        ("ADD d INT AFTER a, ADD e INT AFTER a", "a e d b c"),
        ("ADD (d INT, e INT)", "a b c d e"),
        ("MODIFY c INT FIRST", "c a b"),
        ("MODIFY c INT", "a b c"),
        ("CHANGE a z INT AFTER c", "b c z"),
        ("ADD d INT AFTER z, CHANGE a z INT", "z d b c"),
        ("DROP a, ADD a INT", "b c a"),
        ("MODIFY a INT AFTER c, ADD d INT", "b c a d"),
        ("CHANGE a b INT, CHANGE b a INT", "b a c"),
        (
            "RENAME COLUMN a TO b, RENAME COLUMN b TO c, RENAME COLUMN c TO a",
            "b c a",
        ),
        ("DROP COLUMN b, DROP a", "c"),
        ("CHANGE A a INT", "a b c"),
        ("MODIFY `A` INT", "A b c"),
    ] {
        assert_eq!(
            columns(&altered(clauses), "t").join(" "),
            expected,
            "{clauses}"
        );
    }
}

#[test]
fn a_column_is_restated_whole() {
    for (clauses, declared, nullable, supplied, comment) in [
        ("MODIFY a BIGINT", "bigint", true, None, None),
        (
            "MODIFY COLUMN a BIGINT NOT NULL COMMENT 'now'",
            "bigint",
            false,
            None,
            Some("now"),
        ),
        (
            "CHANGE a a INT DEFAULT 2",
            "int",
            true,
            Some(Supplied::Default),
            None,
        ),
        ("ALTER a DROP DEFAULT", "int", false, None, Some("was a")),
        (
            "ALTER COLUMN a SET DEFAULT (2 + 2)",
            "int",
            false,
            Some(Supplied::Default),
            Some("was a"),
        ),
        (
            "MODIFY a INT, ADD PRIMARY KEY (a)",
            "int",
            false,
            None,
            None,
        ),
    ] {
        let schema = altered(clauses);
        let column = &table(&schema, "t").columns[0];

        assert_eq!(column.declared, declared, "{clauses}");
        assert_eq!(column.nullable, nullable, "{clauses}");
        assert_eq!(column.supplied, supplied, "{clauses}");
        assert_eq!(column.comment.as_deref(), comment, "{clauses}");
    }
}

#[test]
fn a_column_of_the_primary_key_stays_required() {
    let schema = folded(
        "CREATE TABLE t (id INT AUTO_INCREMENT PRIMARY KEY);\nALTER TABLE t MODIFY ID BIGINT NULL",
    );
    let id = &table(&schema, "t").columns[0];

    assert_eq!((id.supplied, id.nullable), (None, false));
}

#[test]
fn labels_change_with_the_column() {
    let schema = folded(
        "CREATE TABLE t (s ENUM('a', 'b'));\nALTER TABLE t MODIFY s ENUM('a', 'c', 'b') NOT NULL",
    );
    let s = &table(&schema, "t").columns[0];

    assert_eq!(s.declared, "enum('a','c','b')");
    assert_eq!(
        s.ty,
        crate::DatabaseColumnType::Enum(["a", "c", "b"].map(str::to_owned).to_vec())
    );
}

#[test]
fn what_the_lines_above_say_of_a_column_survives_a_change_of_it() {
    let schema = folded(
        "CREATE TABLE t (\n  a INT -- how many\n);\n\
         -- it got too small\nALTER TABLE t MODIFY a BIGINT;\n\
         -- where it is\nALTER TABLE t ADD b INT",
    );
    let docs: Vec<_> = table(&schema, "t")
        .columns
        .iter()
        .map(|own| own.docs.as_deref())
        .collect();

    assert_eq!(docs, [Some("how many"), Some("where it is")]);
}

#[test]
fn tables_are_renamed_one_after_the_other() {
    let schema = folded(
        "CREATE TABLE a (x INT); CREATE TABLE b (y INT);\n\
         RENAME TABLE a TO tmp, b TO a, tmp TO b;\n\
         ALTER TABLE a RENAME = c, COMMENT 'was b';\nALTER TABLE c RENAME c",
    );

    assert_eq!(columns(&schema, "b"), ["x"]);
    assert_eq!(columns(&schema, "c"), ["y"]);
    assert_eq!(table(&schema, "c").comment.as_deref(), Some("was b"));
}

#[test]
fn a_copy_has_all_but_the_foreign_keys() {
    let schema = folded(
        "CREATE TABLE p (id INT PRIMARY KEY);\n\
         CREATE TABLE t (a INT COMMENT 'x', CHECK (a > 1), FOREIGN KEY (a) REFERENCES p (id)) COMMENT 'y';\n\
         CREATE TABLE u LIKE t;\nCREATE TABLE IF NOT EXISTS u (LIKE p);\n\
         ALTER TABLE u DROP CHECK u_chk_1, ADD KEY other (a)",
    );
    let u = table(&schema, "u");

    assert_eq!(u.comment.as_deref(), Some("y"));
    assert_eq!(u.columns[0].comment.as_deref(), Some("x"));
    assert_eq!(foreign_keys(&schema, "u"), [""; 0]);
    assert_eq!(indexes(&schema, "u"), ["other (a)"]);
}
