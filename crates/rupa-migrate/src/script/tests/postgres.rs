use super::*;

fn validate(sql: &str) -> Result<(), ScriptError> {
    validate_script(sql, DialectId::Postgres)
}

fn forbidden(rule: ScriptRule, at: usize) -> Result<(), ScriptError> {
    Err(ScriptError::Forbidden { rule, at })
}

#[test]
fn keeps_quotes_comments_and_dollar_bodies_as_single_units() {
    let scripts = [
        "SELECT 'a;''b', \"a;\"\"b\"; -- COMMIT\n",
        "SELECT E'it\\'s; \\\\', e'x''y', U&'d\\0061t;a';",
        "/* outer /* COMMIT; */ still comment */ SELECT 1;",
        "CREATE FUNCTION f() RETURNS void AS $$ BEGIN COMMIT; END $$ LANGUAGE plpgsql;",
        "DO $body$ BEGIN PERFORM 1; $$ nested $$; END $body$;",
        "SELECT $1, price$, a$b FROM t WHERE x = $2;",
        "SET LOCAL lock_timeout = '1s'; SET CONSTRAINTS ALL DEFERRED;",
        "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE; SELECT 'set_config';",
        "UPDATE t SET a = 1; ALTER TABLE t ALTER COLUMN a SET DEFAULT 0;",
        "PREPARE q AS SELECT 1; COPY t FROM '/srv/data.csv';",
        "CREATE TABLE notes (id bigint, \"end\" text, rollback_count int);",
    ];

    for script in scripts {
        assert_eq!(validate(script), Ok(()), "{script}");
    }
}

#[test]
fn refuses_changes_to_how_strings_are_read() {
    let scripts = [
        ("SET LOCAL standard_conforming_strings = off", 10),
        ("SELECT 1; set local Standard_Conforming_Strings to off", 20),
        ("SET LOCAL \"standard_conforming_strings\" = off", 10),
        ("SET standard_conforming_strings = off", 0),
        ("SET SESSION standard_conforming_strings = off", 0),
        ("RESET standard_conforming_strings", 0),
        (
            "SELECT set_config('standard_conforming_strings', 'off', true)",
            7,
        ),
        ("ALTER ROLE app SET standard_conforming_strings = off", 19),
        ("ALTER DATABASE app RESET standard_conforming_strings", 25),
        (
            "UPDATE pg_settings SET setting = 'off' WHERE name = 'standard_conforming_strings'",
            7,
        ),
        (
            "WITH s AS (SELECT 1) UPDATE pg_catalog.pg_settings SET setting = 'off'",
            39,
        ),
    ];

    for (script, at) in scripts {
        assert_eq!(
            validate(script),
            forbidden(ScriptRule::SessionState, at),
            "{script}"
        );
    }

    let allowed = [
        "SELECT name, setting FROM pg_settings WHERE name = 'standard_conforming_strings';",
        "SELECT current_setting('standard_conforming_strings');",
        "SET LOCAL backslash_quote = off; SET LOCAL escape_string_warning = off;",
    ];

    for script in allowed {
        assert_eq!(validate(script), Ok(()), "{script}");
    }
}

#[test]
fn rejects_unterminated_quotes_comments_and_bodies() {
    let scripts = [
        ("SELECT 'oops", 7),
        ("SELECT E'it\\'s", 7),
        ("SELECT \"oops", 7),
        ("SELECT 1; /* a /* b */", 10),
        ("SELECT $$oops", 7),
        ("SELECT $a$ body $b$", 7),
    ];

    for (script, offset) in scripts {
        assert_eq!(
            validate(script),
            Err(ScriptError::Unterminated(offset)),
            "{script}"
        );
    }
}

#[test]
fn rejects_runner_owned_statement_classes() {
    let scripts = [
        (
            "CREATE TABLE a (id int); COMMIT;",
            ScriptRule::TransactionControl,
            25,
        ),
        ("begin; SELECT 1", ScriptRule::TransactionControl, 0),
        ("START TRANSACTION", ScriptRule::TransactionControl, 0),
        ("SELECT 1;\nROLLBACK", ScriptRule::TransactionControl, 10),
        ("END", ScriptRule::TransactionControl, 0),
        ("SAVEPOINT s", ScriptRule::TransactionControl, 0),
        ("RELEASE s", ScriptRule::TransactionControl, 0),
        ("PREPARE TRANSACTION 'x'", ScriptRule::TransactionControl, 0),
        ("SET search_path = other", ScriptRule::SessionState, 0),
        (
            "SET SESSION AUTHORIZATION other",
            ScriptRule::SessionState,
            0,
        ),
        ("SET \"search_path\" = other", ScriptRule::SessionState, 0),
        ("RESET ALL", ScriptRule::SessionState, 0),
        (
            "SELECT set_config('search_path', 'other', false)",
            ScriptRule::SessionState,
            7,
        ),
        ("UNLISTEN *", ScriptRule::SessionState, 0),
        ("COPY t TO STDOUT", ScriptRule::ClientCommand, 0),
        ("DISCARD ALL", ScriptRule::SessionState, 0),
        ("LISTEN events", ScriptRule::SessionState, 0),
        ("COPY t FROM STDIN", ScriptRule::ClientCommand, 0),
        ("\\i other.sql", ScriptRule::ClientCommand, 0),
        (
            "SELECT pg_advisory_unlock_all()",
            ScriptRule::AdvisoryLock,
            7,
        ),
        (
            "SELECT PG_TRY_ADVISORY_LOCK(1)",
            ScriptRule::AdvisoryLock,
            7,
        ),
        ("DELETE FROM _rupa_migrations", ScriptRule::ReservedName, 12),
        (
            "ALTER TABLE t RENAME TO \"_RUPA_hidden\"",
            ScriptRule::ReservedName,
            24,
        ),
        (
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; END",
            ScriptRule::AtomicBody,
            51,
        ),
    ];

    for (script, rule, at) in scripts {
        assert_eq!(validate(script), forbidden(rule, at), "{script}");
    }
}

#[test]
fn rejects_unicode_escaped_identifiers() {
    let scripts = [
        ("DELETE FROM U&\"\\005Frupa_migrations\"", 12),
        ("SELECT U&\"pg\\005Fadvisory_unlock_all\"()", 7),
        ("SELECT u&\"set\\005Fconfig\"('a', 'b', false)", 7),
        ("SELECT 1; UPDATE public.U&\"x\" SET a = 1", 24),
    ];

    for (script, at) in scripts {
        assert_eq!(
            validate(script),
            forbidden(ScriptRule::UnicodeIdentifier, at),
            "{script}"
        );
    }
}

#[test]
fn unicode_strings_and_separated_ampersands_are_allowed() {
    let scripts = [
        "SELECT U&'d\\0061t\\+000061';",
        "SELECT u & \"flags\" FROM t;",
        "SELECT u &\"flags\" FROM t;",
        "SELECT mu&\"flags\" FROM t;",
    ];

    for script in scripts {
        assert_eq!(validate(script), Ok(()), "{script}");
    }
}

fn split(sql: &str) -> Vec<&str> {
    split_script(sql, DialectId::Postgres)
        .expect("valid script")
        .into_iter()
        .map(|range| &sql[range])
        .collect()
}

#[test]
fn splits_statements_at_unquoted_semicolons_only() {
    let script = "CREATE TABLE a (s text DEFAULT ';');\nDO $$ BEGIN PERFORM 1; END $$;\n/* ; */ SELECT \"x;y\" FROM a";

    assert_eq!(
        split(script),
        [
            "CREATE TABLE a (s text DEFAULT ';')",
            "\nDO $$ BEGIN PERFORM 1; END $$",
            "\n/* ; */ SELECT \"x;y\" FROM a",
        ]
    );
}

#[test]
fn skips_empty_and_comment_only_statements() {
    let script = ";; -- leading\nSELECT 1; ; /* only */ ;\n-- trailing\n";

    assert_eq!(split(script), [" -- leading\nSELECT 1"]);
    assert!(split("  -- nothing\n/* at all */").is_empty());
}

#[test]
fn splitting_validates_the_whole_script_first() {
    let scripts = [
        (
            "CREATE INDEX CONCURRENTLY i ON t (a); COMMIT;",
            forbidden(ScriptRule::TransactionControl, 38),
        ),
        ("SELECT 1; SELECT 'oops", Err(ScriptError::Unterminated(17))),
    ];

    for (script, expected) in scripts {
        assert_eq!(
            split_script(script, DialectId::Postgres).map(drop),
            expected,
            "{script}"
        );
    }
}

#[test]
fn refuses_to_split_dialects_without_known_boundaries() {
    for dialect in [DialectId::Sqlite, DialectId::Memory] {
        assert_eq!(
            split_script("SELECT 1; SELECT 2", dialect),
            Err(ScriptError::Dialect(dialect)),
            "{dialect:?}"
        );
    }
}
