//! What errors show of a statement: neither its literals nor its comments,
//! which may hold secrets.

use std::error::Error as StdError;
use std::iter;

use super::{assert_hides, refusal};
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

/// Checks that `script` is refused and that the error shows nothing of the
/// statement.
fn assert_hidden(script: &str) {
    let (refused, _) = assert_redacted(script);

    assert!(refused.to_string().contains("(`***`)"), "{refused}");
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

        assert!(
            refused
                .to_string()
                .contains("ALTER TABLE gone ADD k text DEFAULT"),
            "{refused}"
        );
        assert!(refused.to_string().contains("***`)"), "{refused}");
        assert_eq!(text, script, "the field isn't redacted");
    }
}

#[test]
fn what_comes_before_a_literal_is_shown() {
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
fn a_line_that_cant_be_split_isnt_shown_from_its_first_quote_on() {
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
        "COMMENT ON TABLE t IS 'unclosed;\nSELECT dblink_exec('\n  host=x password=hunter2 \
         sslmode=off');\n-- don't",
        "COMMENT ON TABLE t IS 'unclosed;\nSELECT dblink_exec('\n  host=x;password=hunter2;\
         sslmode=off');\n-- don't",
        "COMMENT ON TABLE t IS 'unclosed;\nSELECT dblink_exec('\n  host=x password=hunter2 \
         sslmode=off');\nCOMMENT ON TABLE u IS 'unclosed too;",
    ] {
        assert_hidden(script);
    }
}

#[test]
fn nothing_is_shown_if_text_touches_a_quote() {
    for value in [
        "'pa'hunter2'x'",
        "'pa' my hunter2 phrase'x'",
        "'pa' hunter2; phrase'x'",
        "E'pa'hunter2'x'",
        "U&'pa'hunter2'x'",
        "$$pa$$hunter2 $$x$$",
        "$a$pa$a$hunter2 'x'",
        "'pa'\"hunter2\"",
        "'pa'1hunter2'x'",
        "'pa'!hunter2'x'",
        "'pa'language 'hunter2'",
        "hunter2''",
        "f(hunter2'x')",
        "\"pa\"hunter2\"x\"",
        "hunter2; SELECT 'a'b",
    ] {
        let script = format!("ALTER TABLE gone ADD k text DEFAULT {value}");
        assert_hidden(&script);
    }

    for script in [
        "COMMENT ON TABLE t IS 'it's; hunter2 isn't'",
        "SELECT 'it's; ALTER TABLE gone ADD hunter2 text DEFAULT 'isn't'",
    ] {
        assert_hidden(script);
    }
}

#[test]
fn an_identifier_that_may_hold_a_literal_is_masked() {
    let (refused, _) = assert_redacted("ALTER TABLE gone ADD \"a text DEFAULT 'hunter2'\" int");

    assert!(
        refused
            .to_string()
            .contains("(`ALTER TABLE gone ADD \"***\" int`)"),
        "{refused}"
    );
}

#[test]
fn a_statement_after_well_formed_literals_is_shown() {
    let refused = refusal(&[
        "CREATE FUNCTION f() RETURNS int AS $$SELECT 1$$LANGUAGE sql;
         SELECT 'it''s', U&'a', N'b', b'1', x'f', E'c', \"c\".\"d\", 'e'::text;
         ALTER TABLE gone ADD \"k\" text",
    ]);

    assert!(
        refused
            .to_string()
            .contains("(`ALTER TABLE gone ADD \"k\" text`)"),
        "{refused}"
    );
}

/// Checks that the last statement of each of `cases`, which is refused, is
/// shown as the text beside it, without the secret.
fn assert_shown(cases: &[(&str, &str)]) {
    for (script, expected) in cases {
        assert_hides(&refusal(&[script]), script, SECRET, expected);
    }
}

#[test]
fn a_setting_of_a_routine_is_masked() {
    const MADE: &str = "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'";

    for (sql, expected) in [
        (
            "DROP FUNCTION f(); ALTER FUNCTION f() SET app.token = hunter2",
            "ALTER FUNCTION f***",
        ),
        (
            "DROP FUNCTION f(); ALTER ROUTINE public.f() SET app.token TO hunter2",
            "ALTER ROUTINE public.f***",
        ),
        (
            "CREATE FUNCTION f() RETURNS int SET app.token = hunter2 LANGUAGE sql AS 'SELECT 1'",
            "CREATE FUNCTION f***",
        ),
        (
            "CREATE PROCEDURE \"f\"() SET app.token TO hunter2 LANGUAGE sql AS 'SELECT 1'",
            "CREATE PROCEDURE \"f\"***",
        ),
    ] {
        let script = format!("{MADE}; {sql}");

        assert_hides(&refusal(&[&script]), &script, SECRET, expected);
    }
}

#[test]
fn what_a_trigger_or_an_aggregate_is_given_is_masked() {
    assert_shown(&[
        (
            "CREATE TABLE t (a int); DROP TABLE t;
             CREATE TRIGGER x AFTER INSERT ON t FOR EACH ROW EXECUTE FUNCTION notify(hunter2)",
            "CREATE TRIGGER x ***",
        ),
        (
            "CREATE TABLE t (a int); DROP TABLE t; CREATE OR REPLACE CONSTRAINT TRIGGER x \
             AFTER INSERT ON t FOR EACH ROW EXECUTE PROCEDURE notify(1, hunter2)",
            "CREATE OR REPLACE CONSTRAINT TRIGGER x ***",
        ),
        (
            "CREATE AGGREGATE a(int) (SFUNC = f, STYPE = text);
             CREATE AGGREGATE a(int) (SFUNC = f, STYPE = text, INITCOND = hunter2)",
            "CREATE AGGREGATE a***",
        ),
    ]);
}

#[test]
fn a_statement_that_takes_bare_values_shows_only_its_keywords() {
    assert_shown(&[
        ("FROBNICATE hunter2", "***"),
        ("DO LANGUAGE hunter2 'x'", "DO LANGUAGE ***"),
        ("SET search_path = hunter2", "SET ***"),
        ("ALTER ROLE app SET search_path = hunter2", "ALTER ROLE ***"),
        (
            "ALTER DATABASE app SET search_path TO hunter2",
            "ALTER DATABASE ***",
        ),
        (
            "ALTER SYSTEM SET search_path = hunter2",
            "ALTER SYSTEM SET ***",
        ),
        (
            "CREATE SUBSCRIPTION search_path CONNECTION 'x' PUBLICATION p WITH (slot_name = hunter2)",
            "CREATE SUBSCRIPTION ***",
        ),
        (
            "CREATE USER MAPPING FOR search_path SERVER s OPTIONS (password hunter2)",
            "CREATE USER MAPPING ***",
        ),
        (
            "CREATE SERVER search_path FOREIGN DATA WRAPPER w OPTIONS (password hunter2)",
            "CREATE SERVER ***",
        ),
        (
            "CREATE TEXT SEARCH DICTIONARY search_path (TEMPLATE = simple, STOPWORDS = hunter2)",
            "CREATE TEXT ***",
        ),
        (
            "CREATE COLLATION search_path (PROVIDER = icu, RULES = hunter2)",
            "CREATE COLLATION ***",
        ),
        (
            "CREATE EXTENSION e; DROP EXTENSION e; ALTER EXTENSION e UPDATE TO hunter2",
            "ALTER EXTENSION e ***",
        ),
        (
            "COPY search_path FROM STDIN WITH (NULL hunter2)",
            "COPY ***",
        ),
    ]);
}

#[test]
fn a_list_of_options_is_masked() {
    assert_shown(&[
        (
            "ALTER TABLE gone SET (own.token = hunter2)",
            "ALTER TABLE gone SET ***",
        ),
        (
            "CREATE TABLE t (a int); CREATE TABLE t (a int) WITH (own.token = hunter2)",
            "CREATE TABLE t (a int) WITH ***",
        ),
        (
            "CREATE INDEX i ON gone USING own (a) WITH (token = hunter2)",
            "CREATE INDEX i ON gone USING own (a) WITH ***",
        ),
        (
            "CREATE FOREIGN TABLE t (a int) SERVER s OPTIONS (password hunter2)",
            "CREATE FOREIGN ***",
        ),
        (
            "ALTER TABLE gone ADD c int OPTIONS (token hunter2)",
            "ALTER TABLE gone ADD c int OPTIONS ***",
        ),
        (
            "CREATE TYPE search_path (INPUT = f, DEFAULT = hunter2)",
            "CREATE TYPE search_path (INPUT ***",
        ),
        (
            "CREATE SCHEMA s CREATE TRIGGER x AFTER INSERT ON t FOR EACH ROW \
             EXECUTE FUNCTION f(hunter2)",
            "CREATE SCHEMA s ***",
        ),
    ]);
}

#[test]
fn a_statement_without_values_is_shown_whole() {
    const MADE: &str = "CREATE VIEW v AS SELECT 1 AS a; DROP VIEW v; CREATE SCHEMA s;
        DROP SCHEMA s; CREATE FUNCTION f(int) RETURNS int LANGUAGE sql AS 'SELECT 1';
        DROP FUNCTION f(int); CREATE TYPE mood AS ENUM ('a'); DROP TYPE mood;
        CREATE SEQUENCE q; DROP SEQUENCE q";

    for sql in [
        "ALTER VIEW v RENAME TO w",
        "DROP MATERIALIZED VIEW v",
        "CREATE VIEW s.v AS WITH x AS (SELECT 1) SELECT * FROM x",
        "ALTER SCHEMA s RENAME TO r",
        "DROP FUNCTION f(int)",
        "ALTER TYPE mood ADD ATTRIBUTE a numeric(3, 1)",
        "ALTER SEQUENCE q OWNED BY NONE",
        "DROP TRIGGER x ON v",
    ] {
        let script = format!("{MADE}; {sql}");

        assert_hides(&refusal(&[&script]), &script, SECRET, sql);
    }
}
