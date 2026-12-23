//! Tests of splitting SQLite scripts, with triggers.

use super::*;

fn tokenize(sql: &str) -> Result<(), SplitError> {
    Tokens::new(sql, Grammar::Sqlite).try_for_each(|token| token.map(drop))
}

#[test]
fn quotes_and_comments_tokenize_whole() {
    assert_eq!(
        kinds("'a;' \"b;\" `c;` [d;] -- e;\n/* f; */;", Grammar::Sqlite),
        [
            (TokenKind::StringLiteral, "'a;'"),
            (TokenKind::Space, " "),
            (TokenKind::QuotedIdentifier, "\"b;\""),
            (TokenKind::Space, " "),
            (TokenKind::QuotedIdentifier, "`c;`"),
            (TokenKind::Space, " "),
            (TokenKind::QuotedIdentifier, "[d;]"),
            (TokenKind::Space, " "),
            (TokenKind::Comment, "-- e;"),
            (TokenKind::Space, "\n"),
            (TokenKind::Comment, "/* f; */"),
            (TokenKind::Terminator, ";"),
        ]
    );
}

#[test]
fn unterminated_quotes_and_comments_are_refused() {
    let cases = [
        ("SELECT 'oops", 7),
        ("SELECT \"oops", 7),
        ("SELECT [oops", 7),
        ("SELECT `oops", 7),
        ("SELECT 1; /*/", 10),
    ];

    for (sql, at) in cases {
        assert_eq!(tokenize(sql), Err(SplitError::Unterminated(at)), "{sql}");
    }
}

#[test]
fn scripts_split_at_terminators() {
    let cases = [
        (
            "CREATE TABLE t (a TEXT DEFAULT ';'); -- ;\nINSERT INTO [t;] VALUES (\"b;\");",
            vec![
                "CREATE TABLE t (a TEXT DEFAULT ';')",
                " -- ;\nINSERT INTO [t;] VALUES (\"b;\")",
            ],
        ),
        (
            "CREATE TABLE trigger_log (trigger TEXT); BEGIN; END; ;",
            vec!["CREATE TABLE trigger_log (trigger TEXT)", " BEGIN", " END"],
        ),
        (
            "CREATE INDEX i ON t (a); SELECT 1",
            vec!["CREATE INDEX i ON t (a)", " SELECT 1"],
        ),
    ];

    for (sql, statements) in cases {
        assert_eq!(split(sql, Grammar::Sqlite), Ok(statements), "{sql}");
    }
}

#[test]
fn a_trigger_is_one_statement() {
    let triggers = [
        "CREATE TRIGGER t AFTER INSERT ON a BEGIN SELECT 1; END",
        "create temp trigger t AFTER INSERT ON a BEGIN SELECT 1; SELECT 2; end",
        "CREATE /* c */ TEMPORARY TRIGGER IF NOT EXISTS t BEFORE DELETE ON a BEGIN SELECT 1; \
         -- ; END\n END -- done",
        "CREATE TRIGGER t UPDATE OF b ON a WHEN CASE WHEN new.b THEN 1 END BEGIN \
         UPDATE a SET b = CASE b WHEN 1 THEN ';' ELSE CASE WHEN 2 THEN 3 END END; \
         SELECT CASE WHEN 1 THEN 2 END; DELETE FROM \"end\"; END",
        "CREATE TRIGGER trigger INSERT ON a BEGIN SELECT begin FROM a; END",
        "EXPLAIN QUERY PLAN CREATE TRIGGER t INSERT ON a BEGIN SELECT 1; END",
    ];

    for trigger in triggers {
        let script = format!("SELECT 1;{trigger}\n;SELECT 2; END");
        let trigger = format!("{trigger}\n");

        assert_eq!(
            split(&script, Grammar::Sqlite),
            Ok(vec!["SELECT 1", trigger.as_str(), "SELECT 2", " END"])
        );
        assert_eq!(split(&trigger, Grammar::Sqlite), Ok(vec![trigger.as_str()]));
    }
}

#[test]
fn a_trigger_without_an_end_is_refused() {
    let cases = [
        ("CREATE TRIGGER t", 7),
        ("CREATE TRIGGER t; SELECT 1", 7),
        ("CREATE TRIGGER t INSERT ON a BEGIN SELECT 1;", 7),
        ("CREATE TRIGGER t INSERT ON a BEGIN SELECT 1 END;", 7),
        (
            "SELECT 1; CREATE TEMP TRIGGER t INSERT ON a BEGIN SELECT CASE 1 WHEN 1 THEN 2 END;",
            22,
        ),
        ("CREATE TRIGGER t INSERT ON a BEGIN SELECT 1; END x", 7),
    ];

    for (sql, at) in cases {
        assert_eq!(
            split(sql, Grammar::Sqlite),
            Err(SplitError::Trigger(at)),
            "{sql}"
        );
    }
}
