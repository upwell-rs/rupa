use rupa_sql::script::SplitError;

use super::*;

#[test]
fn validates_quotes_comments_and_semicolons_without_splitting() {
    let scripts = [
        "SELECT 'a;''b', \"a;\"\"b\", `x``y`, [a;b]; -- hi\n",
        "/* ' ignored */ SELECT 1;",
        "SELECT 'é'; -- tail",
        "SELECT 'a\\'; SELECT 1;",
        "SELECT 1; /**/",
        "CREATE TRIGGER t AFTER INSERT ON a BEGIN DELETE FROM b; END; COMMIT;",
    ];

    for script in scripts {
        assert_eq!(
            validate_script(script, DialectId::Sqlite),
            Ok(()),
            "{script}"
        );
    }
}

#[test]
fn rejects_unterminated_quotes_and_comments_before_dispatch() {
    let scripts = [
        ("SELECT 'oops", 7),
        ("SELECT \"oops", 7),
        ("SELECT [oops", 7),
        ("SELECT `oops", 7),
        ("SELECT 1; /* oops", 10),
        ("SELECT 1; /*/", 10),
    ];

    for (script, offset) in scripts {
        assert_eq!(
            validate_script(script, DialectId::Sqlite),
            Err(ScriptError::Unterminated(offset)),
            "{script}"
        );
    }
}

#[test]
fn rejects_reserved_names_the_authorizer_cannot_see() {
    let scripts = [
        ("ALTER TABLE users RENAME TO _rupa_x;", 28),
        ("ALTER TABLE users RENAME TO \"_RUPA_x\";", 28),
        ("ALTER TABLE users RENAME TO [_rupa_x];", 28),
        ("ALTER TABLE users RENAME TO `_rupa_x`;", 28),
        ("SELECT 1; DELETE FROM _rupa_migrations;", 22),
    ];

    for (script, at) in scripts {
        assert_eq!(
            validate_script(script, DialectId::Sqlite),
            Err(ScriptError::Forbidden {
                rule: ScriptRule::ReservedName,
                at
            }),
            "{script}"
        );
    }
}

#[test]
fn reserved_prefixes_in_string_literals_and_longer_words_are_data() {
    let scripts = [
        "INSERT INTO notes VALUES ('_rupa_migrations');",
        "CREATE TABLE app_rupa_notes(id INTEGER);",
        "CREATE TABLE \"rupa_notes\"(id INTEGER);",
    ];

    for script in scripts {
        assert_eq!(
            validate_script(script, DialectId::Sqlite),
            Ok(()),
            "{script}"
        );
    }
}

#[test]
fn splits_a_script_with_a_trigger() {
    let script = "SELECT ';'; CREATE TRIGGER t INSERT ON a BEGIN DELETE FROM b; END; SELECT 2";
    let statements: Vec<_> = split_script(script, DialectId::Sqlite)
        .expect("the script splits")
        .into_iter()
        .map(|range| &script[range])
        .collect();

    assert_eq!(
        statements,
        [
            "SELECT ';'",
            " CREATE TRIGGER t INSERT ON a BEGIN DELETE FROM b; END",
            " SELECT 2"
        ]
    );
    assert_eq!(
        split_script(
            "CREATE TRIGGER t INSERT ON a BEGIN SELECT 1;",
            DialectId::Sqlite
        ),
        Err(ScriptError::from(SplitError::Trigger(7)))
    );
    assert_eq!(
        split_script("SELECT 1; DROP TABLE _rupa_x", DialectId::Sqlite),
        Err(ScriptError::Forbidden {
            rule: ScriptRule::ReservedName,
            at: 21
        })
    );
}
