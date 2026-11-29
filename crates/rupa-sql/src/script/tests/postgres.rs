use super::*;

#[test]
fn semicolons_inside_quotes_comments_and_bodies_stay_in_their_statement() {
    let cases = [
        (
            "SELECT 'a;''b'; SELECT 2",
            vec!["SELECT 'a;''b'", " SELECT 2"],
        ),
        (
            "SELECT \"a;\"\"b\"; SELECT 2",
            vec!["SELECT \"a;\"\"b\"", " SELECT 2"],
        ),
        (
            "SELECT E'it\\'s;'; SELECT 2",
            vec!["SELECT E'it\\'s;'", " SELECT 2"],
        ),
        (
            "SELECT 'C:\\'; SELECT 2",
            vec!["SELECT 'C:\\'", " SELECT 2"],
        ),
        (
            "/* a /* ; */ b */ SELECT 1",
            vec!["/* a /* ; */ b */ SELECT 1"],
        ),
        (
            "SELECT 1 -- ;\n; SELECT 2",
            vec!["SELECT 1 -- ;\n", " SELECT 2"],
        ),
        (
            "DO $body$ BEGIN PERFORM 1; $$ nested $$; END $body$; SELECT 2",
            vec![
                "DO $body$ BEGIN PERFORM 1; $$ nested $$; END $body$",
                " SELECT 2",
            ],
        ),
        (
            "SELECT $1, price$ FROM t; END",
            vec!["SELECT $1, price$ FROM t", " END"],
        ),
        (";; -- only\n; /* c */", vec![]),
    ];

    for (sql, expected) in cases {
        assert_eq!(split(sql, Grammar::Postgres), Ok(expected), "{sql}");
    }
}

#[test]
fn unsplittable_scripts_are_refused() {
    let cases = [
        ("SELECT 'oops", SplitError::Unterminated(7)),
        ("SELECT E'it\\'s", SplitError::Unterminated(7)),
        ("SELECT 1; /* a /* b */", SplitError::Unterminated(10)),
        ("SELECT $a$ body $b$", SplitError::Unterminated(7)),
        ("\\i other.sql", SplitError::ClientCommand(0)),
        (
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; END",
            SplitError::AtomicBody(51),
        ),
    ];

    for (sql, error) in cases {
        assert_eq!(split(sql, Grammar::Postgres), Err(error), "{sql}");
    }
}
