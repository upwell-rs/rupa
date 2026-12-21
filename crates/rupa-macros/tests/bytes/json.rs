//! A `Bytes` field marked `#[column(json)]` is stored as JSON.

use rupa::core::StorageKind;

use super::*;

/// A row keeping its bytes as JSON, plain and nullable.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "documents", get, insert)]
pub struct Document {
    #[id]
    id: i64,
    #[column(json)]
    payload: Bytes,
    #[column(json)]
    extra: Option<Bytes>,
    plain: Bytes,
}

#[test]
fn a_json_byte_field_is_a_json_column_and_the_others_are_not() {
    let kinds: Vec<_> = Document::COLUMNS[1..]
        .iter()
        .map(|column| (column.kind, column.column_type))
        .collect();

    assert_eq!(
        kinds,
        [
            (StorageKind::Json, ColumnType::Json),
            (StorageKind::Json, ColumnType::Json),
            (StorageKind::Scalar, ColumnType::Bytes),
        ]
    );
}

#[test]
fn a_json_byte_field_is_written_as_json_and_reads_back() {
    let document = Document {
        id: 1,
        payload: Bytes::from(BODY.to_vec()),
        extra: None,
        plain: Bytes::from(BODY.to_vec()),
    };
    let other = Document {
        id: 2,
        extra: Some(Bytes::from(vec![9])),
        ..document.clone()
    };
    let mut db = MemoryDb::new();

    let documents = [document, other];

    db.register::<Document>();
    insert::<Document>()
        .values(&documents)
        .affected()
        .execute(&db)
        .expect("inserts");
    let [document, other] = documents;

    assert!(
        document
            .insert_values()
            .skip(1)
            .map(ValueRef::into_value)
            .eq([
                Value::Json(serde_json::json!(BODY)),
                Value::Null(SqlType::Json),
                body(),
            ])
    );
    assert_eq!(
        get::<Document>(&1).execute(&db).expect("get runs"),
        Some(document)
    );
    assert_eq!(
        get::<Document>(&2).execute(&db).expect("get runs"),
        Some(other)
    );
}
