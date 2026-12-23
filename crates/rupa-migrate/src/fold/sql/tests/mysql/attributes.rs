//! What a column supplies, refuses and says of itself.

use super::*;
use crate::Supplied;

/// What each column of `t (columns)` supplies, and whether it takes `NULL`.
fn supplied(columns: &str) -> Vec<(Option<Supplied>, bool)> {
    table(&folded(&format!("CREATE TABLE t ({columns})")), "t")
        .columns
        .iter()
        .map(|column| (column.supplied, column.nullable))
        .collect()
}

#[test]
fn a_default_supplies_unless_it_is_null() {
    for text in [
        "1",
        "-5",
        "'it''s'",
        "\"double\"",
        r"'back\'",
        "N'q'",
        "_utf8mb4'x'",
        "(1 + 1)",
        "CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3)",
        "now()",
        "b'1' COMMENT 'NULL'",
    ] {
        assert_eq!(
            supplied(&format!("c DATETIME(3) DEFAULT {text}")),
            [(Some(Supplied::Default), true)],
            "{text}"
        );
    }

    for text in [
        "DEFAULT NULL",
        "DEFAULT (NULL)",
        "DEFAULT ((NULL))",
        "ON UPDATE NOW()",
        "",
    ] {
        assert_eq!(
            supplied(&format!("c DATETIME {text}")),
            [(None, true)],
            "{text}"
        );
    }
}

#[test]
fn the_last_of_what_is_said_twice_counts() {
    assert_eq!(supplied("c INT NOT NULL NULL"), [(None, true)]);
    assert_eq!(supplied("c INT DEFAULT 1 DEFAULT NULL"), [(None, true)]);
    assert_eq!(
        supplied("c INT DEFAULT NULL DEFAULT 1"),
        [(Some(Supplied::Default), true)]
    );
}

#[test]
fn a_counter_and_a_key_refuse_null() {
    assert_eq!(
        supplied("a INT AUTO_INCREMENT UNIQUE, b INT KEY COMMENT 'x', c INT, KEY (c)"),
        [
            (Some(Supplied::Identity), false),
            (None, false),
            (None, true)
        ]
    );
    assert_eq!(supplied("a SERIAL"), [(Some(Supplied::Identity), false)]);
    assert_eq!(
        supplied("a INT SERIAL DEFAULT VALUE"),
        [(Some(Supplied::Identity), false)]
    );
    assert_eq!(
        supplied("a INT, b INT, PRIMARY KEY (A)"),
        [(None, false), (None, true)]
    );
}

#[test]
fn a_generated_column_is_computed() {
    assert_eq!(
        supplied("a INT, b INT AS (a + 1), c INT GENERATED ALWAYS AS (a) STORED NOT NULL"),
        [
            (None, true),
            (Some(Supplied::Computed), true),
            (Some(Supplied::Computed), false)
        ]
    );
}

#[test]
fn comments_belong_to_the_column_and_the_table() {
    let schema = folded(
        "CREATE TABLE first (a INT);\n\
         -- Those who sign in.\n\
         CREATE TABLE users (\n\
           -- how it is reached\n\
           mail INT COMMENT 'an \"address\"', -- the first\n\
           name INT COMMENT ''\n\
         ) COMMENT='a' ENGINE=InnoDB, COMMENT 'People'",
    );
    let users = table(&schema, "users");

    assert_eq!(users.comment.as_deref(), Some("People"));
    assert_eq!(users.docs.as_deref(), Some("Those who sign in."));
    assert_eq!(users.columns[0].comment.as_deref(), Some("an \"address\""));
    assert_eq!(
        users.columns[0].docs.as_deref(),
        Some("how it is reached\nthe first")
    );
    assert_eq!(users.columns[1].comment, None);
}

#[test]
fn two_minus_signs_without_a_space_start_no_comment() {
    let schema = folded(
        "CREATE TABLE t (a INT, b INT AS (a--1), CHECK (a > 5--1),\n\
         c INT AS (a --1\n), d INT);\n\
         ALTER TABLE t DROP CHECK t_chk_1",
    );

    assert_eq!(columns(&schema, "t"), ["a", "b", "c", "d"]);
}
