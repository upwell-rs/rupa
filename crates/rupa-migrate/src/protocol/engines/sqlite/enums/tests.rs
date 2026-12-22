use super::*;

fn column() -> EnumColumn {
    EnumColumn {
        schema: None,
        table: "orders".to_owned(),
        column: "status".to_owned(),
        set: false,
        before: vec!["it's new"],
        after: vec!["open"],
    }
}

fn row(name: &str, default: Option<&str>, generated: bool) -> Vec<Value> {
    vec![
        Value::Text(name.to_owned()),
        default.map_or(Value::Null(rupa_core::SqlType::Text), |default| {
            Value::Text(default.to_owned())
        }),
        Value::I64(i64::from(generated)),
    ]
}

#[test]
fn a_column_is_updated_unless_it_is_generated() {
    let found = |generated| {
        has_rows(
            &column(),
            "it's new",
            vec![
                row("id", None, false),
                row("STATUS", Some("'open'"), generated),
            ],
        )
    };

    assert_eq!(found(false), Ok(true));
    assert_eq!(found(true), Ok(false));
}

#[test]
fn a_missing_column_and_a_default_that_would_be_stale_are_refused() {
    let missing = has_rows(&column(), "it's new", vec![row("id", None, false)]);

    assert!(matches!(missing, Err(EnumColumnError::Missing { .. })));

    for default in ["'it''s new'", "('it''s new')"] {
        let stale = has_rows(
            &column(),
            "it's new",
            vec![row("status", Some(default), false)],
        );

        assert!(
            matches!(stale, Err(EnumColumnError::Default { .. })),
            "{default}"
        );
    }
}
