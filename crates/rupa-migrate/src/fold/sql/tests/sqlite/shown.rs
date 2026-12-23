//! How a statement is shown in an error: up to its first literal, which may
//! be in double quotes.

use super::*;

#[test]
fn a_statement_is_shown_up_to_its_first_literal() {
    for (sql, expected) in [
        (
            "ALTER TABLE \"gone\" ADD a TEXT DEFAULT 'secret'",
            "`ALTER TABLE \"gone\" ADD a TEXT DEFAULT ***`",
        ),
        (
            "ALTER TABLE \"gone\" ADD \"a\" TEXT DEFAULT \"secret\"",
            "`ALTER TABLE \"gone\" ADD \"a\" TEXT DEFAULT ***`",
        ),
        (
            "ALTER TABLE main.\"gone\" DROP [a] -- secret",
            "`ALTER TABLE main.\"gone\" DROP [a]`",
        ),
        (
            "CREATE INDEX i ON gone (\"secret\")",
            "`CREATE INDEX i ON gone (***`",
        ),
        (
            "UPDATE sqlite_schema SET sql = \"secret\"",
            "`UPDATE sqlite_schema SET sql = ***`",
        ),
        ("ATTACH x'5ec7e7' AS \"secret\"", "`ATTACH "),
    ] {
        let text = refusal(sql).to_string();

        assert!(text.contains(expected), "{sql}: {text}");
        assert!(!text.contains("secret"), "{sql}: {text}");
    }
}

#[test]
fn nothing_is_shown_where_the_quotes_are_out_of_step() {
    for sql in [
        "INSERT INTO t VALUES ('it's secret'); ATTACH ' more' AS x",
        "INSERT INTO t VALUES (\"5\" secret\"); ATTACH \" more\" AS x",
        "ATTACH 'secret",
    ] {
        let text = refusal(sql).to_string();

        assert!(!text.contains("secret"), "{sql}: {text}");
        assert!(!text.contains("more"), "{sql}: {text}");
    }
}

/// Checks that the last statement of each of `cases`, which can't be read
/// after `t (a, b)`, is shown as the text beside it, without `hunter2`.
fn assert_shown(cases: &[(&str, &str)]) {
    for (sql, expected) in cases {
        let refused = refusal(&format!("CREATE TABLE t (a TEXT, b TEXT);\n{sql}"));

        assert_hides(&refused, sql, "hunter2", expected);
    }
}

#[test]
fn the_reason_doesnt_tell_a_string_either() {
    assert_shown(&[
        (
            "CREATE INDEX i ON t (a) WHERE b = \"hunter2\"",
            "CREATE INDEX i ON t (a) WHERE b = ***",
        ),
        (
            "CREATE INDEX i ON t (a || \"hunter2\")",
            "CREATE INDEX i ON t (a || ***",
        ),
        (
            "CREATE INDEX i ON t (\"hunter2\")",
            "CREATE INDEX i ON t (***",
        ),
        (
            "CREATE INDEX i ON t ('hunter2')",
            "CREATE INDEX i ON t (***",
        ),
        (
            "CREATE INDEX i ON t (a, (\"hunter2\") COLLATE nocase DESC)",
            "CREATE INDEX i ON t (a, (***",
        ),
    ]);
}

#[test]
fn a_name_that_may_have_swallowed_a_literal_is_masked() {
    assert_shown(&[
        (
            "ALTER TABLE gone ADD [a TEXT DEFAULT \"hunter2\"]",
            "ALTER TABLE gone ADD [***]",
        ),
        (
            "ALTER TABLE gone ADD `a TEXT DEFAULT \"hunter2\"`",
            "ALTER TABLE gone ADD `***`",
        ),
        (
            "ALTER TABLE gone ADD \"a TEXT DEFAULT [hunter2]\"",
            "ALTER TABLE gone ADD \"***\"",
        ),
    ]);
}

#[test]
fn a_word_that_is_a_default_is_a_string() {
    assert_shown(&[
        (
            "ALTER TABLE gone ADD k TEXT DEFAULT hunter2",
            "ALTER TABLE gone ADD k TEXT DEFAULT ***",
        ),
        (
            "ALTER TABLE gone ADD k TEXT DEFAULT [hunter2]",
            "ALTER TABLE gone ADD k TEXT DEFAULT ***",
        ),
        (
            "ALTER TABLE gone ADD k TEXT DEFAULT NULL -- hunter2",
            "ALTER TABLE gone ADD k TEXT DEFAULT NULL",
        ),
    ]);
}

#[test]
fn no_word_with_an_underscore_may_touch_a_literal() {
    assert_shown(&[
        ("ALTER TABLE gone ADD k TEXT DEFAULT _hunter2''", "***"),
        ("ALTER TABLE gone ADD k TEXT DEFAULT _utf8'hunter2'", "***"),
        (
            "ALTER TABLE gone ADD k TEXT CHECK (k <> x'22' OR k = 'hunter2')",
            "ALTER TABLE gone ADD k TEXT CHECK (k <> x***",
        ),
    ]);
}

#[test]
fn a_statement_that_may_hold_a_key_shows_only_its_keywords() {
    assert_shown(&[
        ("ATTACH app AS a KEY hunter2", "ATTACH ***"),
        (
            "ATTACH DATABASE [app.db] AS a KEY [hunter2]",
            "ATTACH DATABASE ***",
        ),
        ("PRAGMA key = hunter2; DROP TABLE _rupa_x", "PRAGMA ***"),
        (
            "VACUUM INTO \"file:copy.db?key=hunter2\"; DROP TABLE _rupa_x",
            "VACUUM ***",
        ),
        (
            "CREATE VIRTUAL TABLE v USING own(hunter2); DROP TABLE _rupa_x",
            "CREATE VIRTUAL ***",
        ),
    ]);
}
