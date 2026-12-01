use super::*;

const RENDERED: &str = "ALTER TABLE `credentials` RENAME COLUMN `digest` TO `hash`";
const TABLE: TableRef = TableRef::new("credentials");

fn row(name: &str, clause: &str) -> Vec<Value> {
    vec![Value::Text(name.to_owned()), Value::Text(clause.to_owned())]
}

fn rename(checks: Vec<Vec<Value>>) -> Result<String, ValidationError> {
    statement(RENDERED, TABLE, "digest", "hash", checks).map(Cow::into_owned)
}

#[test]
fn a_column_without_checks_renames_as_rendered() {
    let checks = vec![
        row("credentials_chk_1", "(length(`secret`) = 4)"),
        row("mine", "(`handle` <> _utf8mb4'`digest`')"),
        row("quoted", "(`handle` <> _utf8mb4'it\\'s `digest`')"),
        row("doubled", "(`handle` <> _utf8mb4'it''s `digest`')"),
    ];

    let renamed =
        statement(RENDERED, TABLE, "digest", "hash", checks).expect("no check uses the column");

    assert!(matches!(renamed, Cow::Borrowed(RENDERED)));
}

#[test]
fn length_checks_are_dropped_and_recreated_over_the_new_name() {
    let checks = vec![
        row("credentials_chk_1", "(length(`DIGEST`) = 4)"),
        row("credentials_chk_2", "(length(`digest`) <= 16)"),
    ];

    assert_eq!(
        rename(checks).expect("rupa's length checks are rewritten"),
        "ALTER TABLE `credentials` RENAME COLUMN `digest` TO `hash`, \
         DROP CHECK `credentials_chk_1`, ADD CONSTRAINT `credentials_chk_1` CHECK (length(`hash`) = 4), \
         DROP CHECK `credentials_chk_2`, ADD CONSTRAINT `credentials_chk_2` CHECK (length(`hash`) <= 16)"
    );
}

#[test]
fn quoted_names_keep_their_escapes() {
    let checks = vec![row("odd`name", "(length(`di``gest`) = 4)")];

    let renamed = statement(
        "ALTER TABLE `credentials` RENAME COLUMN `di``gest` TO `ha``sh`",
        TABLE,
        "di`gest",
        "ha`sh",
        checks,
    )
    .expect("a quoted length check is rewritten");

    assert!(renamed.ends_with(
        ", DROP CHECK `odd``name`, ADD CONSTRAINT `odd``name` CHECK (length(`ha``sh`) = 4)"
    ));
}

#[test]
fn any_other_check_on_the_column_is_refused_by_name() {
    let refused = [
        "(`digest` <> _binary'')",
        "(length(`digest`) > 4)",
        "(length(`digest`) = 4 or (`handle` = 'x'))",
        "((length(`digest`) = 4) and (`handle` <> 'x'))",
        "(octet_length(`digest`) = 4)",
        "(length(`digest`) = -4)",
        "(length(`digest`) = )",
    ];

    for clause in refused {
        let checks = vec![
            row("credentials_chk_1", "(length(`digest`) = 4)"),
            row("user_check", clause),
        ];

        let error = rename(checks).expect_err(clause);

        assert!(
            matches!(
                &error,
                ValidationError::CheckedRename { table, column, constraint }
                    if table == "credentials" && column == "digest" && constraint == "user_check"
            ),
            "{clause}: {error:?}"
        );
    }
}

#[test]
fn unterminated_input_names_nothing() {
    assert!(!references("(`digest", "digest"));
    assert!(!references("('`digest`", "digest"));
    assert_eq!(length_check("(length(`digest", "digest"), None);
}
