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
fn trigger_free_scripts_split_at_terminators() {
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
fn triggers_are_refused() {
    let cases = [
        ("CREATE TRIGGER t AFTER INSERT ON a BEGIN SELECT 1; END;", 7),
        (
            "SELECT 1; create temp trigger t AFTER INSERT ON a BEGIN SELECT 1; END",
            22,
        ),
        (
            "CREATE /* c */ TEMPORARY TRIGGER IF NOT EXISTS t BEFORE DELETE ON a BEGIN SELECT 1; END",
            25,
        ),
    ];

    for (sql, at) in cases {
        assert_eq!(
            split(sql, Grammar::Sqlite),
            Err(SplitError::Trigger(at)),
            "{sql}"
        );
    }
}
