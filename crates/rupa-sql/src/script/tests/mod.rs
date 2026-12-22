//! Tests of splitting scripts into tokens and statements.

mod mysql;
mod postgres;
mod roundtrip;
mod sqlite;

use super::*;

const MYSQL: Grammar = Grammar::MySql(Backslash::Unknown);
const MYSQL_LITERAL: Grammar = Grammar::MySql(Backslash::Literal);

fn split(sql: &str, grammar: Grammar) -> Result<Vec<&str>, SplitError> {
    Script::parse(sql, grammar).map(|script| script.statements().collect())
}

fn kinds(sql: &str, grammar: Grammar) -> Vec<(TokenKind, &str)> {
    Tokens::new(sql, grammar)
        .map(|token| token.map(|token| (token.kind(), token.text())))
        .collect::<Result<_, _>>()
        .expect("tokenizes")
}

#[test]
fn tokens_cover_the_script_contiguously() {
    let scripts = [
        ("SELECT 'a;b', `c` -- d\n/* e */ FROM t;", MYSQL),
        ("SELECT E'x', \"y\", $$z$$ FROM t; -- c", Grammar::Postgres),
        ("SELECT [a], `b`, \"c\" FROM t; /* d */", Grammar::Sqlite),
    ];

    for (sql, grammar) in scripts {
        let mut next = 0;

        for token in Tokens::new(sql, grammar) {
            let token = token.expect("tokenizes");

            assert_eq!(token.at(), next, "{sql}");
            assert_eq!(&sql[token.range()], token.text(), "{sql}");

            next = token.range().end;
        }

        assert_eq!(next, sql.len(), "{sql}");
    }
}

#[test]
fn statements_borrow_from_the_script() {
    let sql = String::from("SELECT 1; SELECT 2");
    let script = Script::parse(&sql, MYSQL).expect("valid script");

    for statement in script.statements() {
        let start = statement.as_ptr() as usize - sql.as_ptr() as usize;

        assert_eq!(&sql[start..start + statement.len()], statement);
    }

    assert_eq!(script.as_str(), sql);
}

#[test]
fn ranges_match_statements() {
    let sql = "SELECT 1; -- c\nSELECT ';'; ;";
    let script = Script::parse(sql, MYSQL).expect("valid script");
    let ranged: Vec<&str> = script.ranges().map(|range| &sql[range]).collect();

    assert_eq!(ranged, script.statements().collect::<Vec<_>>());
}

#[test]
fn inspect_errors_stop_parsing_before_boundary_errors() {
    #[derive(Debug, PartialEq)]
    enum Refused {
        Word(usize),
        Split(SplitError),
    }

    impl From<SplitError> for Refused {
        fn from(e: SplitError) -> Self {
            Self::Split(e)
        }
    }

    let sql = "SELECT 1; END";
    let refuse_end = |token: &Token<'_>| match token.text() {
        "END" => Err(Refused::Word(token.at())),
        _ => Ok(()),
    };

    assert_eq!(
        Script::parse_with(sql, MYSQL, refuse_end).map(drop),
        Err(Refused::Word(10))
    );
    assert_eq!(
        Script::parse_with(sql, MYSQL, |_| Ok::<_, Refused>(())).map(drop),
        Err(Refused::Split(SplitError::CompoundStatement(10)))
    );
}

#[test]
fn a_refusal_tells_the_byte_it_is_at() {
    let cases = [
        ("SELECT 'a", MYSQL_LITERAL, SplitError::Unterminated(7), 7),
        (r"SELECT 'a\''", MYSQL, SplitError::AmbiguousEscape(7), 7),
        (
            "SELECT 1; END",
            MYSQL,
            SplitError::CompoundStatement(10),
            10,
        ),
        (
            "CREATE FUNCTION f() BEGIN ATOMIC",
            Grammar::Postgres,
            SplitError::AtomicBody(26),
            26,
        ),
        ("\nDELIMITER", MYSQL, SplitError::Delimiter(1), 1),
        ("SELECT /*! 1; */", MYSQL, SplitError::Executable(12), 12),
        (
            r"SELECT \G",
            Grammar::Postgres,
            SplitError::ClientCommand(7),
            7,
        ),
        (
            "CREATE TRIGGER t",
            Grammar::Sqlite,
            SplitError::Trigger(7),
            7,
        ),
    ];

    for (sql, grammar, refused, expected) in cases {
        let error = split(sql, grammar).expect_err("the script is refused");
        assert_eq!(error, refused, "{sql}");
        assert_eq!(error.at(), expected, "{sql}");
    }
}
