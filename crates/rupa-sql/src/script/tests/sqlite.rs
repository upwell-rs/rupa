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
