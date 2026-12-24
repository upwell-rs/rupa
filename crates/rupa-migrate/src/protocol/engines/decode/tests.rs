//! Tests of decoding journal rows.

use std::convert::Infallible;

use super::*;

/// A row of the coverage query whose claim is a `kind` row.
fn claim(kind: &str) -> Vec<Value> {
    let checksum = || Value::Bytes(vec![7; 32].into());

    vec![
        Value::Text(kind.into()),
        Value::I64(4),
        Value::Text("2".into()),
        checksum(),
        Value::Text(status::APPLIED.into()),
        Value::Text("1".into()),
        checksum(),
    ]
}

/// A version of rupa without parts reads the row of one as coverage by the
/// attempt that committed it, and has to refuse the journal.
#[test]
fn coverage_by_a_forward_attempt_is_refused() {
    let snapshot = decode_coverage::<Infallible>(vec![claim("snapshot")]);
    let part = decode_coverage::<Infallible>(vec![claim("up")]);

    assert!(matches!(snapshot, Ok(Some(_))));
    assert!(matches!(part, Err(Error::History(message)) if message == "invalid coverage row"));
}

#[test]
fn an_unfinished_row_names_its_attempt_and_its_parts() {
    let row = |parts| {
        vec![
            Value::I64(4),
            Value::Text("2".into()),
            Value::Bytes(vec![7; 32].into()),
            Value::I64(parts),
        ]
    };
    let none = decode_unfinished::<Infallible>(Vec::new());
    let two = decode_unfinished::<Infallible>(vec![row(2)]);
    let negative = decode_unfinished::<Infallible>(vec![row(-1)]);

    assert!(matches!(none, Ok(None)));
    assert_eq!(
        two.expect("a valid row"),
        Some(Unfinished::new(
            4,
            "2".into(),
            Checksum::from_bytes([7; 32]),
            2
        ))
    );
    assert!(matches!(negative, Err(Error::History(_))));
}
