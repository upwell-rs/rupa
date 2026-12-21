use super::*;

/// An integer is narrowed to the width asked for when it fits, and any
/// other type asked for is an `I64`.
#[test]
fn an_integer_is_narrowed_when_it_fits() {
    let cases = [
        (7, SqlType::I16, Some(Value::I16(7))),
        (70_000, SqlType::I16, None),
        (70_000, SqlType::I32, Some(Value::I32(70_000))),
        (i64::MAX, SqlType::I32, None),
        (i64::MAX, SqlType::I64, Some(Value::I64(i64::MAX))),
        (-1, SqlType::Text, Some(Value::I64(-1))),
    ];

    for (n, want, expected) in cases {
        assert_eq!(Value::narrowed(n, want), expected, "{n} as {want:?}");
    }
}
