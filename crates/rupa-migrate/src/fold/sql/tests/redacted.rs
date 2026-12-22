//! What errors show of a statement: neither its literals nor its comments,
//! which may hold secrets.

use std::error::Error as StdError;
use std::iter;

use super::refusal;
use crate::{FoldError, FoldErrorKind};

const SECRET: &str = "hunter2";

/// Checks that `script` is refused and that neither form of the error shows
/// the secret in it, and returns the statement's own text.
fn assert_redacted(script: &str) -> (FoldError, String) {
    let refused = refusal(&[script]);
    let displayed = refused.to_string();
    let debugged = format!("{refused:?}");
    let text = refused
        .statement
        .as_ref()
        .expect("a statement")
        .text
        .clone();

    assert!(!displayed.contains(SECRET), "{displayed}");
    assert!(!debugged.contains(SECRET), "{debugged}");

    (refused, text)
}

#[test]
fn a_literal_is_masked_however_it_is_written() {
    let literals = [
        "'hunter2'",
        "'it''s hunter2'",
        r"E'a\'hunter2'",
        "N'hunter2'",
        "U&'hunter2'",
        "$$hunter2$$",
        "$tag$\n  hunter2\n$tag$",
        "'\nhunter2'",
    ];

    for literal in literals {
        let script = format!("ALTER TABLE gone ADD k text DEFAULT {literal}");
        let (refused, text) = assert_redacted(&script);

        assert!(refused.to_string().contains("'***'"), "{refused}");
        assert_eq!(text, script, "the field isn't redacted");
    }
}

#[test]
fn what_surrounds_a_literal_is_shown() {
    let (refused, _) = assert_redacted(
        "ALTER TABLE gone /* hunter2 */ ADD k text -- hunter2\n  DEFAULT 'hunter2' NOT NULL",
    );

    assert_eq!(
        refused.to_string(),
        "1, line 1 (`ALTER TABLE gone  ADD k text` ...): \
         no earlier migration creates table `gone`"
    );
}

#[test]
fn a_line_that_cant_be_split_is_cut_at_its_first_quote() {
    let scripts = [
        "ALTER ROLE app PASSWORD 'hunter2",
        "ALTER ROLE app PASSWORD E'hunter2",
        "ALTER ROLE app PASSWORD N'hunter2",
        "ALTER ROLE app PASSWORD U&'hunter2",
        "ALTER ROLE app PASSWORD $$hunter2",
        "ALTER ROLE app PASSWORD \"hunter2",
        "ALTER ROLE app /* hunter2",
        "ALTER ROLE app PASSWORD 'x;\nINSERT INTO t VALUES ('hunter2');",
        "SELECT 'a\nhunter2'; ALTER ROLE app PASSWORD 'x",
        r"ALTER ROLE app PASSWORD U&'hunter2\zzzz'",
        "COMMIT PREPARED 'hunter2';",
        r"\password hunter2",
    ];

    for script in scripts {
        let (refused, _) = assert_redacted(script);

        assert!(refused.to_string().contains("***"), "{refused}");
    }
}

#[test]
fn a_syntax_error_quotes_nothing_of_the_statement() {
    let (refused, _) = assert_redacted(r"ALTER ROLE app PASSWORD U&'hunter2\zzzz'");
    let causes: Vec<_> = iter::successors(StdError::source(&refused), |&error| error.source())
        .map(ToString::to_string)
        .collect();

    assert!(
        matches!(*refused.kind, FoldErrorKind::Syntax(_)),
        "{refused:?}"
    );
    assert!(
        causes.iter().all(|cause| !cause.contains(": z")),
        "{causes:?}"
    );
}

#[test]
fn what_an_unclosed_quote_turns_around_isnt_shown() {
    for script in [
        "COMMENT ON TABLE t IS 'unclosed;\nSELECT dblink_exec('\n  host=x password=hunter2');",
        "COMMENT ON TABLE t IS E'unclosed;\nSELECT dblink_exec('\n  password=hunter2');",
        "COMMENT ON TABLE t IS U&'unclosed;\nSELECT dblink_exec('\n  password=hunter2');",
        "COMMENT ON TABLE \"t IS 'x';\nSELECT \"a\", dblink_exec('\n  password=hunter2');",
        "DO $$ BEGIN;\nPERFORM dblink_exec($$\n  password=hunter2$$);",
        "COMMENT ON TABLE t IS 'unclosed;\nSELECT f('\n  password=hunter2 \\g');",
        "ALTER ROLE app PASSWORD hunter2';",
        "ALTER ROLE app PASSWORD my hunter2 phrase';",
        "ALTER TABLE gone ADD k text DEFAULT $$pa$$hunter2$$x$$",
        "DO $ BEGIN PERFORM f(password=hunter2) $$;",
    ] {
        let (refused, _) = assert_redacted(script);

        assert!(refused.to_string().contains("(`***`)"), "{refused}");
    }
}

#[test]
fn what_touches_a_quote_isnt_shown() {
    for (value, shown) in [
        ("'pa'hunter2'x'", "'***'***"),
        ("E'pa'hunter2'x'", "'***'***"),
        ("U&'pa'hunter2'x'", "U&'***'***"),
        ("$$pa$$hunter2 $$x$$", "'***'***"),
        ("$a$pa$a$hunter2 'x'", "'***'***"),
        ("'pa'\"hunter2\"", "'***'***"),
        ("'pa'1hunter2'x'", "'***'***"),
        ("'pa'!hunter2'x'", "***"),
        ("hunter2''", "***"),
        ("f(hunter2'x')", "***"),
        ("\"pa\"hunter2\"x\"", "\"pa\"***"),
        ("\"a text DEFAULT 'hunter2'\"", "\"***\""),
    ] {
        let script = format!("ALTER TABLE gone ADD k text DEFAULT {value}");
        let (refused, _) = assert_redacted(&script);
        let expected = format!("(`ALTER TABLE gone ADD k text DEFAULT {shown}`)");

        assert!(refused.to_string().contains(&expected), "{refused}");
    }

    let (refused, _) = assert_redacted("COMMENT ON TABLE t IS 'it's; hunter2 isn't'");

    assert!(refused.to_string().contains("'***'***`"), "{refused}");

    let (refused, _) =
        assert_redacted("SELECT 'it's; ALTER TABLE gone ADD hunter2 text DEFAULT 'isn't'");

    assert!(refused.to_string().contains("(`***`)"), "{refused}");
}

#[test]
fn a_statement_after_well_formed_literals_is_shown() {
    let refused = refusal(&[
        "CREATE FUNCTION f() RETURNS int AS $$SELECT 1$$LANGUAGE sql;
         SELECT 'it''s', U&'a', N'b', \"c\".\"d\", 'e'::text;
         ALTER TABLE gone ADD \"k\" text",
    ]);

    assert!(
        refused
            .to_string()
            .contains("(`ALTER TABLE gone ADD \"k\" text`)"),
        "{refused}"
    );
}
