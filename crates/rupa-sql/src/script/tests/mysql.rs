use super::*;

#[test]
fn semicolons_inside_quotes_and_comments_stay_in_their_statement() {
    let cases = [
        ("SELECT 'a;b'; SELECT 2", vec!["SELECT 'a;b'", " SELECT 2"]),
        (
            "SELECT \"a;b\"; SELECT 2",
            vec!["SELECT \"a;b\"", " SELECT 2"],
        ),
        (
            "SELECT `a;b` FROM t; SELECT 2",
            vec!["SELECT `a;b` FROM t", " SELECT 2"],
        ),
        ("SELECT 'a'';b'", vec!["SELECT 'a'';b'"]),
        ("SELECT \"a\"\";b\"", vec!["SELECT \"a\"\";b\""]),
        ("SELECT `a``;b`", vec!["SELECT `a``;b`"]),
        ("SELECT 'a\\\\;b'", vec!["SELECT 'a\\\\;b'"]),
        (
            "SELECT 1 -- ;\n; SELECT 2",
            vec!["SELECT 1 -- ;\n", " SELECT 2"],
        ),
        (
            "SELECT 1 # ;\n; SELECT 2",
            vec!["SELECT 1 # ;\n", " SELECT 2"],
        ),
        (
            "SELECT 1 /* ; */; SELECT 2",
            vec!["SELECT 1 /* ; */", " SELECT 2"],
        ),
        ("SELECT /*+ BKA(t) ; */ 1", vec!["SELECT /*+ BKA(t) ; */ 1"]),
        ("SELECT 5--1; SELECT 2", vec!["SELECT 5--1", " SELECT 2"]),
        (
            "SELECT 1 --\n; SELECT 2",
            vec!["SELECT 1 --\n", " SELECT 2"],
        ),
        (
            "SELECT 'é;' ; SELECT 'ü'",
            vec!["SELECT 'é;' ", " SELECT 'ü'"],
        ),
        (
            "SELECT price$, 9col FROM t",
            vec!["SELECT price$, 9col FROM t"],
        ),
    ];

    for (sql, expected) in cases {
        assert_eq!(split(sql, MYSQL), Ok(expected), "{sql}");
    }
}

#[test]
fn empty_and_comment_only_statements_are_skipped() {
    let cases = [
        (";; SELECT 1;;\n ; ", vec![" SELECT 1"]),
        ("SELECT 1; -- trailing\n", vec!["SELECT 1"]),
        ("SELECT 1; # trailing", vec!["SELECT 1"]),
        ("SELECT 1; /* trailing */ \n\t", vec!["SELECT 1"]),
        ("/* only */ -- comments\n# here", vec![]),
        ("", vec![]),
        ("   \n", vec![]),
    ];

    for (sql, expected) in cases {
        assert_eq!(split(sql, MYSQL), Ok(expected), "{sql:?}");
    }
}

#[test]
fn backslashes_split_by_the_sessions_escape_mode() {
    let literal = [
        (
            "SELECT 'C:\\'; SELECT 1",
            vec!["SELECT 'C:\\'", " SELECT 1"],
        ),
        ("SELECT 'a\\''; b'", vec!["SELECT 'a\\''; b'"]),
        (
            "SELECT \"a\\\"; SELECT 1",
            vec!["SELECT \"a\\\"", " SELECT 1"],
        ),
    ];

    for (sql, expected) in literal {
        assert_eq!(split(sql, MYSQL_LITERAL), Ok(expected), "{sql}");
    }

    let agreeing = [
        "SELECT 'a\\\\'; SELECT 1",
        "SELECT 'a\\nb;'",
        "SELECT 'a\\\\''b'",
        "SELECT \"tab\\t\"",
    ];

    for sql in agreeing {
        assert_eq!(
            split(sql, MYSQL).expect("both readings agree"),
            split(sql, MYSQL_LITERAL).expect("literal reading"),
            "{sql}"
        );
    }

    let ambiguous = [
        ("SELECT 'C:\\'; SELECT 1", 7),
        ("SELECT 'it\\'s'", 7),
        ("SELECT 1; SELECT \"a\\\"; b\"", 17),
        ("SELECT 'a\\\\\\''", 7),
    ];

    for (sql, at) in ambiguous {
        assert_eq!(
            split(sql, MYSQL),
            Err(SplitError::AmbiguousEscape(at)),
            "{sql}"
        );
    }
}

#[test]
fn unterminated_quotes_and_comments_are_refused() {
    let cases = [
        ("SELECT 'oops", 7),
        ("SELECT \"oops", 7),
        ("SELECT `oops", 7),
        ("SELECT 'a'';b", 7),
        ("SELECT 1; /* a ;", 10),
        ("SELECT 1 /*! , 2", 9),
        ("SELECT 1 /*!50003 ", 9),
    ];

    for (sql, at) in cases {
        assert_eq!(
            split(sql, MYSQL),
            Err(SplitError::Unterminated(at)),
            "{sql}"
        );
    }
}

#[test]
fn executable_comments_are_statement_text() {
    let cases = [
        (
            "/*!40101 SET NAMES utf8mb4 */; SELECT 1",
            vec!["/*!40101 SET NAMES utf8mb4 */", " SELECT 1"],
        ),
        (
            "CREATE TABLE t (a INT) /*!50100 ENGINE=InnoDB COMMENT '*/;' */;",
            vec!["CREATE TABLE t (a INT) /*!50100 ENGINE=InnoDB COMMENT '*/;' */"],
        ),
        ("/*M!100000 SELECT 1 */", vec!["/*M!100000 SELECT 1 */"]),
    ];

    for (sql, expected) in cases {
        assert_eq!(split(sql, MYSQL), Ok(expected), "{sql}");
    }

    let refused = [
        ("/*!50003 SELECT 1; SELECT 2 */", 17),
        ("/*!50003 SELECT /* x */ 1 */", 16),
    ];

    for (sql, at) in refused {
        assert_eq!(split(sql, MYSQL), Err(SplitError::Executable(at)), "{sql}");
    }
}

#[test]
fn compound_bodies_without_a_delimiter_are_refused() {
    let cases = [
        ("CREATE PROCEDURE p() BEGIN SELECT 1; END", 37),
        ("CREATE PROCEDURE p() BEGIN SELECT 1; SELECT 2; END;", 47),
        ("CREATE PROCEDURE p() IF x THEN SELECT 1; END IF", 41),
        (
            "CREATE PROCEDURE p() IF x THEN SELECT 1; ELSE SELECT 2; END IF",
            41,
        ),
        ("CREATE PROCEDURE p() lbl: LOOP LEAVE lbl; end LOOP lbl", 42),
        (
            "CREATE PROCEDURE p() REPEAT SET @a = 1; UNTIL @a END REPEAT",
            40,
        ),
        (
            "CREATE PROCEDURE p() CASE @a WHEN 1 THEN DO 1; WHEN 2 THEN DO 2; END CASE",
            47,
        ),
        (
            "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW BEGIN SET NEW.x = ';'; END",
            72,
        ),
    ];

    for (sql, at) in cases {
        assert_eq!(
            split(sql, MYSQL),
            Err(SplitError::CompoundStatement(at)),
            "{sql}"
        );
    }
}

#[test]
fn single_statement_bodies_split_without_a_delimiter() {
    let cases = [
        (
            "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.x = CONCAT(NEW.x, ';'); SELECT 1",
            vec![
                "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.x = CONCAT(NEW.x, ';')",
                " SELECT 1",
            ],
        ),
        (
            "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.x = CASE WHEN NEW.y THEN 'a;' ELSE IF(NEW.z, 'b', 'c') END",
            vec![
                "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.x = CASE WHEN NEW.y THEN 'a;' ELSE IF(NEW.z, 'b', 'c') END",
            ],
        ),
        (
            "CREATE PROCEDURE p() BEGIN END; CREATE FUNCTION f() RETURNS INT DETERMINISTIC RETURN 1",
            vec![
                "CREATE PROCEDURE p() BEGIN END",
                " CREATE FUNCTION f() RETURNS INT DETERMINISTIC RETURN 1",
            ],
        ),
        ("BEGIN; COMMIT", vec!["BEGIN", " COMMIT"]),
        (
            "SELECT `end` FROM t; SELECT 1",
            vec!["SELECT `end` FROM t", " SELECT 1"],
        ),
    ];

    for (sql, expected) in cases {
        assert_eq!(split(sql, MYSQL), Ok(expected), "{sql}");
    }
}

#[test]
fn delimiter_lines_set_the_terminator() {
    let procedure = "DELIMITER $$\nCREATE PROCEDURE p()\nBEGIN\n  SELECT ';';\n  SELECT 2;\nEND$$\nDELIMITER ;\nCALL p();";
    let dump = "DELIMITER ;;\n/*!50003 CREATE*/ /*!50003 TRIGGER t BEFORE INSERT ON a FOR EACH ROW BEGIN SET NEW.x = 1; END */;;\nDELIMITER ;\n";
    let cases = [
        (
            procedure,
            vec![
                "\nCREATE PROCEDURE p()\nBEGIN\n  SELECT ';';\n  SELECT 2;\nEND",
                "\nCALL p()",
            ],
        ),
        (
            dump,
            vec![
                "\n/*!50003 CREATE*/ /*!50003 TRIGGER t BEFORE INSERT ON a FOR EACH ROW BEGIN SET NEW.x = 1; END */",
            ],
        ),
        (
            "delimiter //\nSELECT 1; SELECT 2//",
            vec!["\nSELECT 1; SELECT 2"],
        ),
        ("DELIMITER $$\nSELECT '$$'$$", vec!["\nSELECT '$$'"]),
        (
            "DELIMITER $$\nSELECT 1 -- $$\n$$",
            vec!["\nSELECT 1 -- $$\n"],
        ),
        (
            "SELECT 1; DELIMITER //\nSELECT 2//",
            vec!["SELECT 1", "\nSELECT 2"],
        ),
        ("-- lead\nDELIMITER //\nSELECT 2", vec!["\nSELECT 2"]),
        ("SELECT delimiter FROM t", vec!["SELECT delimiter FROM t"]),
    ];

    for (sql, expected) in cases {
        assert_eq!(split(sql, MYSQL), Ok(expected), "{sql}");
    }
}

#[test]
fn malformed_delimiter_lines_are_refused() {
    let cases = [
        ("DELIMITER", 0),
        ("DELIMITER\nSELECT 1", 0),
        ("DELIMITER   \n", 0),
        ("DELIMITER $$ extra", 0),
        ("SELECT 1;\nDELIMITER '$'", 10),
        ("DELIMITER \\", 0),
        ("DELIMITER `x", 0),
        ("DELIMITER --", 0),
        ("DELIMITER /*", 0),
        ("DELIMITER #", 0),
    ];

    for (sql, at) in cases {
        assert_eq!(split(sql, MYSQL), Err(SplitError::Delimiter(at)), "{sql}");
    }
}

#[test]
fn client_commands_are_refused() {
    assert_eq!(
        split("SELECT 1\\G", MYSQL),
        Err(SplitError::ClientCommand(8))
    );
}

#[test]
fn tokens_name_what_they_read() {
    assert_eq!(
        kinds("DELIMITER //\n/*!5 x */ `a` 'b'//", MYSQL),
        [
            (TokenKind::Delimiter, "DELIMITER //"),
            (TokenKind::Space, "\n"),
            (TokenKind::ExecutableComment, "/*!5"),
            (TokenKind::Space, " "),
            (TokenKind::Word, "x"),
            (TokenKind::Space, " "),
            (TokenKind::ExecutableEnd, "*/"),
            (TokenKind::Space, " "),
            (TokenKind::QuotedIdentifier, "`a`"),
            (TokenKind::Space, " "),
            (TokenKind::StringLiteral, "'b'"),
            (TokenKind::Terminator, "//"),
        ]
    );
}
