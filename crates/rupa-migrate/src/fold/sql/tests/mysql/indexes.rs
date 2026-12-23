//! What indexes are called, and what becomes of their parts.

use super::*;

/// The indexes of `t` after `CREATE TABLE t (body)` and `then`.
fn made(body: &str, then: &str) -> Vec<String> {
    indexes(&folded(&format!("CREATE TABLE t ({body});\n{then}")), "t")
}

#[test]
fn an_index_without_a_name_has_that_of_its_first_column() {
    assert_eq!(
        made(
            "a INT UNIQUE, b INT, `primary` INT, KEY (A, b), INDEX (a DESC), KEY b_2 (a), KEY (b), KEY (B), KEY (`primary`)",
            ""
        ),
        [
            "a! (a)",
            "a_2 (a, b)",
            "a_3 (a)",
            "b (b)",
            "b_2 (a)",
            "b_3 (b)",
            "primary_2 (primary)"
        ]
    );
}

#[test]
fn an_index_on_an_expression_is_functional() {
    assert_eq!(
        made(
            "a INT, KEY ((a + 1)), KEY (((a + 2)), a)",
            "ALTER TABLE t ADD UNIQUE ((a + 3))"
        ),
        [
            "functional_index ((a + 1))",
            "functional_index_2 (((a + 2)), a)",
            "functional_index_3! ((a + 3))"
        ]
    );
}

#[test]
fn a_unique_key_takes_the_name_of_its_index_first() {
    assert_eq!(
        made(
            "a INT, b INT, CONSTRAINT x UNIQUE KEY y (a), CONSTRAINT z UNIQUE (a), CONSTRAINT UNIQUE (b)",
            ""
        ),
        ["b! (b)", "y! (a)", "z! (a)"]
    );
}

#[test]
fn a_dropped_column_leaves_its_indexes() {
    assert_eq!(
        made(
            "a INT, b INT, c TEXT, KEY (a), KEY ab (a, b), UNIQUE ba (b, a), KEY ca (c(5), a)",
            "ALTER TABLE t DROP COLUMN a"
        ),
        ["ab (b)", "ba! (b)", "ca (c(5))"]
    );
    assert_eq!(
        made("a TEXT, b INT, KEY k (a(9), b)", "ALTER TABLE t DROP a"),
        ["k (b)"]
    );
}

#[test]
fn a_prefix_as_long_as_its_column_is_the_column() {
    assert_eq!(
        made(
            "a VARCHAR(9), b TINYTEXT, KEY (a(9)), KEY s (a(5)), KEY (b(63))",
            ""
        ),
        ["a (a)", "b (b(63))", "s (a(5))"]
    );
    assert_eq!(
        made(
            "a VARCHAR(9), KEY s (a(5))",
            "ALTER TABLE t MODIFY a VARCHAR(5); ALTER TABLE t MODIFY a VARCHAR(20)"
        ),
        ["s (a)"]
    );
    assert_eq!(
        made("a VARCHAR(9), KEY s (a(5))", "ALTER TABLE t MODIFY a INT"),
        ["s (a)"]
    );
}

#[test]
fn indexes_are_renamed_at_once() {
    assert_eq!(
        made(
            "a INT, b INT, KEY x (a), KEY y (b), UNIQUE z (a)",
            "ALTER TABLE t RENAME INDEX x TO y, RENAME KEY y TO x, RENAME INDEX z TO Z, ADD INDEX z2 (a)"
        ),
        ["Z! (a)", "x (b)", "y (a)", "z2 (a)"]
    );
    assert_eq!(
        made(
            "a INT, KEY (a)",
            "ALTER TABLE t RENAME INDEX a TO b, ADD INDEX (a)"
        ),
        ["a (a)", "b (a)"]
    );
}

#[test]
fn an_index_is_made_and_dropped_on_its_table() {
    assert_eq!(
        made(
            "a INT, b VARCHAR(9), KEY k (a)",
            "CREATE TABLE u (a INT, KEY k (a));\n\
             CREATE UNIQUE INDEX one USING HASH ON t (a, b(3)) COMMENT 'x' ALGORITHM = INPLACE;\n\
             CREATE FULLTEXT INDEX words ON t (b);\n\
             DROP INDEX k ON t LOCK=NONE;\nALTER TABLE u DROP KEY k"
        ),
        ["one! (a, b(3))", "words (b)"]
    );
}

#[test]
fn the_primary_key_can_be_dropped_by_its_name() {
    for sql in [
        "ALTER TABLE t DROP PRIMARY KEY",
        "ALTER TABLE t DROP INDEX `PRIMARY`",
        "ALTER TABLE t DROP CONSTRAINT `primary`",
        "DROP INDEX `PRIMARY` ON t",
    ] {
        let schema = folded(&format!("CREATE TABLE t (a INT PRIMARY KEY);\n{sql}"));

        assert_eq!(table(&schema, "t").primary_key, [""; 0], "{sql}");
        assert!(!table(&schema, "t").columns[0].nullable, "{sql}");
    }
}

#[test]
fn type_is_a_name_where_one_can_stand() {
    assert_eq!(
        made(
            "id INT, type INT, PRIMARY KEY type (id), KEY type (type), KEY USING BTREE (id), \
             UNIQUE KEY two TYPE BTREE (type)",
            "CREATE TABLE u (type INT); CREATE INDEX type ON u (type); \
             CREATE INDEX three TYPE BTREE ON t (type)"
        ),
        ["id (id)", "three (type)", "two! (type)", "type (type)"]
    );
}

#[test]
fn an_index_of_words_holds_whole_columns() {
    assert_eq!(
        made(
            "a TEXT, b VARCHAR(40), FULLTEXT KEY words (a(20), b(5)), KEY start (a(20))",
            "CREATE FULLTEXT INDEX more ON t (b(9))"
        ),
        ["more (b)", "start (a(20))", "words (a, b)"]
    );
}
