//! Keys, foreign keys and indexes.

use super::*;
use crate::DatabaseIndexPart;

/// The columns of each unique constraint of table `name`.
fn uniques(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    table(schema, name)
        .uniques
        .iter()
        .map(|own| own.columns.join(", "))
        .collect()
}

#[test]
fn keys_that_compare_the_same_are_one() {
    for (keys, primary, expected) in [
        ("UNIQUE (a), UNIQUE (A DESC)", "", &["a"][..]),
        ("UNIQUE (a, b), UNIQUE (b, a)", "", &["a, b", "b, a"]),
        ("UNIQUE (a), PRIMARY KEY (a)", "a", &[]),
        ("PRIMARY KEY (a), UNIQUE (a)", "a", &[]),
        ("UNIQUE (c), UNIQUE (c COLLATE NOCASE)", "", &["c"]),
        ("UNIQUE (c), UNIQUE (c COLLATE binary)", "", &["c", "c"]),
        ("UNIQUE (i), PRIMARY KEY (i)", "i", &["i"]),
    ] {
        let schema = folded(&format!(
            "CREATE TABLE t (a INT, b INT, c TEXT COLLATE nocase, i INTEGER, {keys})"
        ));

        assert_eq!(uniques(&schema, "t"), expected, "{keys}");
        assert_eq!(
            table(&schema, "t").primary_key.join(", "),
            primary,
            "{keys}"
        );
    }
}

#[test]
fn a_foreign_key_may_come_before_what_it_references() {
    let schema = folded(
        "CREATE TABLE child (a INT REFERENCES PARENT, b INT REFERENCES parent (Code), c INT REFERENCES gone,
             self INT, FOREIGN KEY (Self) REFERENCES child CONSTRAINT more CHECK (a > 0));
         CREATE TABLE Parent (id INT PRIMARY KEY, code INT UNIQUE)",
    );

    assert_eq!(
        foreign_keys(&schema, "child"),
        [
            "a -> Parent (id)",
            "b -> Parent (code)",
            "c -> gone ()",
            "self -> child ()"
        ]
    );
}

#[test]
fn a_part_of_an_index_is_a_column_or_an_expression() {
    let schema = folded(
        "CREATE TABLE t (Name TEXT, \"desc\" INT);
         CREATE INDEX i ON t (name DESC, 'NAME', (\"name\") COLLATE nocase ASC, \"desc\", lower(name) DESC, +name)
             WHERE \"desc\" > 1",
    );
    let index = &table(&schema, "t").indexes[0];
    let parts: Vec<_> = index
        .parts
        .iter()
        .map(|part| match part {
            DatabaseIndexPart::Column(column) => format!("column {column}"),
            DatabaseIndexPart::Expression(text) => text.clone(),
            other => panic!("a part of SQLite: {other:?}"),
        })
        .collect();

    assert_eq!(
        parts,
        [
            "column Name",
            "column Name",
            "column Name",
            "column desc",
            "lower(name)",
            "+name"
        ]
    );
    assert_eq!(index.predicate.as_deref(), Some("\"desc\" > 1"));
}

#[test]
fn a_name_in_quotes_that_is_no_column_cant_be_read() {
    assert_unreadable(
        "CREATE TABLE t (a INT)",
        &[
            "CREATE INDEX i ON t (\"b\")",
            "CREATE INDEX i ON t ('b')",
            "CREATE INDEX i ON t (a || \"b\")",
            "CREATE INDEX i ON t (a) WHERE a <> \"b\"",
        ],
    );
}

#[test]
fn a_column_that_isnt_there_is_unknown_in_quotes_no_string_has() {
    for index in ["(b)", "([b])", "(`b`)"] {
        let refused = refusal(&format!(
            "CREATE TABLE t (a INT); CREATE INDEX i ON t {index}"
        ));

        assert!(
            matches!(*refused.kind, FoldErrorKind::Unknown { .. }),
            "{index}: {refused:?}"
        );
    }
}
