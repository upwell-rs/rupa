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
