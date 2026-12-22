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
