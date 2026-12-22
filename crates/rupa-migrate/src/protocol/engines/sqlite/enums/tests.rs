use super::*;
use crate::EnumColumnKind;

fn column() -> EnumColumn {
    EnumColumn {
        schema: None,
        table: "orders".to_owned(),
        column: "status".to_owned(),
        kind: EnumColumnKind::Enum,
        before: vec!["it's new".to_owned()],
        after: vec!["open".to_owned()],
    }
}

fn row(name: &str, default: Option<&str>) -> Vec<Value> {
    let default = default.map_or(Value::Null(rupa_core::SqlType::Text), |default| {
        Value::Text(default.to_owned())
    });

    vec![Value::Text(name.to_owned()), default, Value::I64(0)]
}

fn generated_row(name: &str) -> Vec<Value> {
    vec![
        Value::Text(name.to_owned()),
        Value::Null(rupa_core::SqlType::Text),
        Value::I64(1),
    ]
}

#[test]
fn a_column_is_updated_unless_it_is_generated() {
    let found = |own| has_rows(&column(), "it's new", vec![row("id", None), own]);

    assert_eq!(found(row("STATUS", Some("'open'"))), Ok(true));
    assert_eq!(found(generated_row("STATUS")), Ok(false));
}

#[test]
fn a_missing_column_and_a_default_that_would_be_stale_are_refused() {
    let missing = has_rows(&column(), "it's new", vec![row("id", None)]);

    assert!(matches!(missing, Err(EnumColumnError::Missing { .. })));

    for default in ["'it''s new'", "('it''s new')"] {
        let stale = has_rows(&column(), "it's new", vec![row("status", Some(default))]);

        assert!(
            matches!(stale, Err(EnumColumnError::Default { .. })),
            "{default}"
        );
    }
}

#[test]
fn a_row_that_cant_be_read_isnt_a_missing_column() {
    let unnamed = vec![Value::I64(1), Value::I64(1), Value::I64(0)];
    let mut odd_default = row("status", None);
    let short = vec![Value::Text("status".to_owned())];

    odd_default[1] = Value::I64(1);

    for own in [unnamed, odd_default, short] {
        assert_eq!(
            has_rows(&column(), "it's new", vec![own.clone()]),
            Err(EnumColumnError::Description {
                table: "orders".to_owned(),
            }),
            "{own:?}"
        );
    }
}
