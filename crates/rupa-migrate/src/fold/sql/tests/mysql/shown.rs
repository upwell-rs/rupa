//! How a statement is shown in an error: up to its first literal, and not at
//! all where the quotes of its script are out of step.

use super::*;

/// How the last statement of `script`, which can't be read, is shown.
fn shown(script: &str) -> String {
    refusal(script).to_string()
}

#[test]
fn a_statement_is_shown_up_to_its_first_literal() {
    for (sql, expected) in [
        ("CALL pay(\"secret\", 1)", "CALL pay("),
        ("CALL pay('secret')", "CALL pay("),
        ("CALL pay(_utf8mb4'secret')", "CALL pay(_utf8mb4"),
        ("CALL pay(1) # secret", "CALL pay(1)"),
        ("CALL `it's secret`(1)", "CALL `***`(1)"),
        ("CALL `a \"secret\"`(1)", "CALL `***`(1)"),
    ] {
        let text = shown(sql);

        assert!(text.contains(expected), "{sql}: {text}");
        assert!(!text.contains("secret"), "{sql}: {text}");
    }
}

#[test]
fn a_backslash_ends_no_literal_early() {
    let text = shown("INSERT INTO t VALUES ('c:\\');\nCALL pay('secret')");

    assert!(text.contains("CALL pay("), "{text}");
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn nothing_is_shown_where_the_quotes_are_out_of_step() {
    let text = shown("INSERT INTO t VALUES ('it\\'s secret'); CALL pay(' more')");

    assert!(!text.contains("secret"), "{text}");
    assert!(!text.contains("more"), "{text}");
}

/// Checks that the last statement of each of `cases`, which can't be read, is
/// shown as the text beside it, without `hunter2`.
fn assert_shown(cases: &[(&str, &str)]) {
    for (sql, expected) in cases {
        assert_hides(&refusal(sql), sql, "hunter2", expected);
    }
}

#[test]
fn bytes_written_as_a_number_are_a_literal() {
    for (sql, expected) in [
        (
            "CREATE TABLE u AS SELECT AES_DECRYPT(a, 0x5ec7e7) FROM t",
            "CREATE TABLE u AS SELECT AES_DECRYPT(a, ***",
        ),
        ("CALL pay(1, 0X5ec7e7)", "CALL pay(1, ***"),
        ("CALL pay(1, 0B0110)", "CALL pay(1, ***"),
        ("CALL pay(1, 0b0110)", "CALL pay(1, ***"),
    ] {
        let refused = refusal(sql);

        assert_hides(&refused, sql, "5ec7e7", expected);
        assert_hides(&refused, sql, "0110", expected);
    }
}

#[test]
fn a_body_in_dollar_quotes_hides_the_script() {
    assert_shown(&[
        (
            "CREATE FUNCTION f() RETURNS INT LANGUAGE JAVASCRIPT AS $$ let a = 1; \
             let key = `hunter2`; return 1 $$",
            "***",
        ),
        (
            "CREATE FUNCTION f() RETURNS INT LANGUAGE JAVASCRIPT AS $js$ let a = 1; \
             let key = `hunter2`; return 1 $js$",
            "***",
        ),
    ]);
}

#[test]
fn only_a_character_set_may_touch_a_literal() {
    assert_shown(&[
        ("CALL pay(_hunter2'')", "***"),
        ("CALL pay(_latin1'hunter2')", "CALL pay(_latin1***"),
        ("CALL pay(N'hunter2')", "CALL pay(N***"),
    ]);
}

#[test]
fn a_comment_without_a_space_is_not_shown() {
    assert_shown(&[
        (
            "ALTER TABLE gone DROP a --password hunter2",
            "ALTER TABLE gone DROP a ***",
        ),
        ("CALL pay(1) -- hunter2", "CALL pay(1)"),
    ]);
}

#[test]
fn a_statement_that_may_hold_a_key_shows_only_its_keywords() {
    assert_shown(&[
        ("SET @key = hunter2", "SET ***"),
        ("SET PASSWORD FOR app = hunter2", "SET ***"),
        (
            "CREATE USER app IDENTIFIED BY hunter2; SET sql_mode = 1",
            "CREATE USER ***",
        ),
        (
            "ALTER INSTANCE hunter2; SET sql_mode = 1",
            "ALTER INSTANCE ***",
        ),
        (
            "CHANGE REPLICATION SOURCE TO SOURCE_USER = hunter2",
            "CHANGE REPLICATION ***",
        ),
        (
            "CREATE SERVER hunter2; SET sql_mode = 1",
            "CREATE SERVER ***",
        ),
        ("FROBNICATE hunter2", "***"),
    ]);
}

#[test]
fn a_line_within_a_statement_is_shown_as_far_as_the_statement() {
    assert_shown(&[
        (
            "CREATE USER app\nIDENTIFIED BY hunter2; SET sql_mode = 1",
            "***",
        ),
        (
            "CREATE TABLE u (a INT,\nb INT DEFAULT 'hunter2'); SET sql_mode = 1",
            "b INT DEFAULT ***",
        ),
    ]);
}
