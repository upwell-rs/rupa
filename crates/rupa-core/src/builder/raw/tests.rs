//! Tests of the raw SQL builder.

use super::*;

#[test]
fn run_time_names_and_text_stay_apart_from_static_fragments() {
    let table = String::from("events");
    let order = String::from(" ORDER BY id");

    let statement = raw()
        .sql("DELETE FROM ")
        .ident(table)
        .sql(" WHERE id = ")
        .bind(7i64)
        .sql_unchecked(order)
        .affected()
        .into_statement();

    assert_eq!(
        statement,
        Statement::Raw(RawSql {
            parts: vec![
                RawPart::Sql("DELETE FROM "),
                RawPart::Ident("events".into()),
                RawPart::Sql(" WHERE id = "),
                RawPart::Value(Value::I64(7)),
                RawPart::Unchecked(" ORDER BY id".into()),
            ],
        })
    );
}
