//! Tests of the raw SQL builder.

use bytes::Bytes;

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

#[test]
fn binding_owned_bytes_of_either_type_moves_the_buffer() {
    let (vec, bytes) = (vec![7_u8; 32], Bytes::from(vec![8_u8; 32]));
    let sources = [vec.as_ptr(), bytes.as_ptr()];

    let statement = raw()
        .sql("INSERT INTO blobs VALUES (")
        .bind(vec)
        .sql(", ")
        .bind(bytes)
        .sql(")")
        .affected()
        .into_statement();
    let Statement::Raw(RawSql { parts }) = statement else {
        panic!("expected raw SQL");
    };
    let bound: Vec<_> = parts
        .iter()
        .filter_map(|part| match part {
            RawPart::Value(Value::Bytes(bytes)) => Some(bytes.as_ptr()),
            _ => None,
        })
        .collect();

    assert_eq!(bound, sources);
}
