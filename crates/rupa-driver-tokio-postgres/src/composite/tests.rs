use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, TypeName};
use rupa_core::schema::ColumnType;

use super::*;

/// A composite type of two integers.
static POINT: CustomType = CustomType::composite(
    TypeName::new(None, "point", r#""point""#),
    &[
        CompositeField::new("x", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
        CompositeField::new("y", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
    ],
);

/// The server's description of [`POINT`].
fn point() -> Type {
    Type::new(
        "point".to_owned(),
        0,
        Kind::Composite(vec![
            Field::new("x".to_owned(), Type::INT4),
            Field::new("y".to_owned(), Type::INT4),
        ]),
        "public".to_owned(),
    )
}

/// A record of `count` fields, then of `fields`, each an `int4` of its
/// bytes, then of `trailing`.
fn record(count: i32, fields: &[&[u8]], trailing: &[u8]) -> Vec<u8> {
    let mut out = count.to_be_bytes().to_vec();

    for field in fields {
        out.extend_from_slice(&Type::INT4.oid().to_be_bytes());
        out.extend_from_slice(&i32::try_from(field.len()).expect("short").to_be_bytes());
        out.extend_from_slice(field);
    }

    out.extend_from_slice(trailing);

    out
}

#[test]
fn a_well_formed_record_is_read() {
    let raw = record(2, &[&1_i32.to_be_bytes(), &2_i32.to_be_bytes()], &[]);

    let read = read(&POINT, &point(), Record(&raw)).expect("a point");

    assert_eq!(
        read,
        Value::Composite(CompositeValue::new(
            &POINT,
            vec![Value::I32(1), Value::I32(2)]
        ))
    );
}

#[test]
fn a_record_unlike_its_type_is_malformed() {
    let one = 1_i32.to_be_bytes();
    let whole = record(2, &[&one, &one], &[]);
    let short = whole[..whole.len() - 2].to_vec();
    let cases = [
        (
            "another count",
            record(3, &[&one, &one], &[]),
            Malformed::Count(3),
        ),
        ("a short field", short, Malformed::Short),
        (
            "trailing bytes",
            record(2, &[&one, &one], &[0]),
            Malformed::Trailing,
        ),
    ];

    for (case, raw, expected) in cases {
        let read = read(&POINT, &point(), Record(&raw));

        assert!(
            matches!(read, Err(ReadError::Malformed(found)) if found == expected),
            "{case}: {read:?}"
        );
    }
}

#[test]
fn a_composite_is_never_bound_as_another_type() {
    let value = CompositeValue::new(&POINT, vec![Value::I32(1), Value::I32(2)]);
    let mut out = BytesMut::new();

    let written = write(&value, &Type::INT4, &mut out);

    assert!(
        matches!(
            written.as_ref().map_err(|e| e.downcast_ref::<WriteError>()),
            Err(Some(WriteError::NotComposite(ty))) if *ty == Type::INT4
        ),
        "an int4 is no composite"
    );
}
