//! Tests of the values keys write for id columns, of the keys refused, and
//! of the references a key slices into.

use super::*;
use crate::binary::VarBinary;
use crate::value::ValueRef;
use crate::varchar::VarChar;

fn values<Id, K: IdArg<Id> + ?Sized>(key: &K, columns: usize) -> Result<Vec<Value>, KeyError> {
    key_values::<Id, K>(key, columns)
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

/// A hand-written key that writes one value too many.
struct TwoForOne;

impl IdArg<i64> for TwoForOne {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(&1_i64);
        key.scalar(&2_i64);

        Ok(())
    }
}

#[test]
fn an_id_is_its_own_key() {
    let owned = String::from("main");

    assert_eq!(values::<i64, _>(&7_i64, 1), Ok(vec![Value::I64(7)]));
    assert_eq!(values::<String, _>(&owned, 1), Ok(vec![text("main")]));
    assert_eq!(
        values::<VarChar<8>, _>(&VarChar::<8>::new("main").expect("fits"), 1),
        Ok(vec![text("main")])
    );
    assert_eq!(
        values::<Option<i64>, _>(&None::<i64>, 1),
        Ok(vec![Value::Null(crate::SqlType::I64)])
    );
}

#[test]
fn text_keys_string_and_varchar_ids() {
    assert_eq!(values::<String, str>("main", 1), Ok(vec![text("main")]));
    assert_eq!(values::<String, &str>(&"main", 1), Ok(vec![text("main")]));
    assert_eq!(values::<VarChar<4>, str>("main", 1), Ok(vec![text("main")]));
    assert_eq!(
        values::<VarChar<4>, str>("héé!", 1),
        Ok(vec![text("héé!")]),
        "the bound counts characters, not bytes"
    );
    assert_eq!(
        values::<VarChar<4>, _>(&String::from("main"), 1),
        Ok(vec![text("main")])
    );
}

#[test]
fn text_longer_than_a_varchar_id_is_refused_not_truncated() {
    let refused = KeyError::Text(TooLong { max: 4, len: 5 });

    assert_eq!(values::<VarChar<4>, str>("mains", 1), Err(refused.clone()));
    assert_eq!(
        values::<VarChar<4>, _>(&String::from("mains"), 1),
        Err(refused.clone())
    );
    assert_eq!(values::<VarChar<4>, &str>(&"mains", 1), Err(refused));
}

#[test]
fn byte_keys_check_bounded_and_fixed_ids() {
    let digest = [1_u8, 2, 3, 4];
    let bytes = Value::Bytes(digest.to_vec().into());

    assert_eq!(values::<Vec<u8>, [u8]>(&digest, 1), Ok(vec![bytes.clone()]));
    assert_eq!(
        values::<VarBinary<4>, [u8]>(&digest, 1),
        Ok(vec![bytes.clone()])
    );
    assert_eq!(values::<[u8; 4], [u8]>(&digest, 1), Ok(vec![bytes.clone()]));
    assert_eq!(
        values::<[u8; 4], _>(&digest.to_vec(), 1),
        Ok(vec![bytes.clone()])
    );
    assert_eq!(values::<[u8; 4], _>(&digest, 1), Ok(vec![bytes]));
    assert_eq!(
        values::<VarBinary<3>, [u8]>(&digest, 1),
        Err(KeyError::Bytes(BytesTooLong { max: 3, len: 4 }))
    );
    assert_eq!(
        values::<[u8; 4], [u8]>(&digest[..3], 1),
        Err(KeyError::ByteLength {
            expected: 4,
            len: 3
        })
    );
    assert_eq!(
        values::<[u8; 4], _>(&vec![0_u8; 5], 1),
        Err(KeyError::ByteLength {
            expected: 4,
            len: 5
        })
    );
}

#[test]
fn composite_keys_take_borrowed_or_owned_parts_in_field_order() {
    let stack = String::from("main");
    let owned = (stack.clone(), String::from("a.b"));
    let expected = Ok(vec![text("main"), text("a.b")]);

    assert_eq!(values::<(String, String), _>(&("main", "a.b"), 2), expected);
    assert_eq!(values::<(String, String), _>(&owned, 2), expected);
    assert_eq!(values::<(String, String), _>(&(&stack, "a.b"), 2), expected);
    assert_eq!(
        values::<(VarChar<4>, i64, Vec<u8>, bool), _>(&("main", 7, &[9_u8][..], true), 4),
        Ok(vec![
            text("main"),
            Value::I64(7),
            Value::Bytes(vec![9].into()),
            Value::Bool(true)
        ])
    );
}

#[test]
fn a_refused_part_refuses_the_composite_key() {
    assert_eq!(
        values::<(String, VarChar<2>), _>(&("main", "abc"), 2),
        Err(KeyError::Text(TooLong { max: 2, len: 3 }))
    );
}

#[test]
fn a_key_must_write_one_value_per_id_column() {
    assert_eq!(
        values::<i64, _>(&TwoForOne, 1),
        Err(KeyError::Arity {
            expected: 1,
            found: 2
        })
    );
    assert_eq!(
        values::<(String, String), _>(&("main", "a.b"), 3),
        Err(KeyError::Arity {
            expected: 3,
            found: 2
        })
    );
}

/// The text values `refs` holds, in order.
fn written<'k>(refs: &KeyRefs<'k>) -> Vec<&'k str> {
    refs.as_slice()
        .iter()
        .map(|value| match value {
            ValueRef::Text(part) => *part,
            other => panic!("only text was written, got {other:?}"),
        })
        .collect()
}

#[test]
fn key_refs_hold_four_values_inline_and_spill_the_rest_in_order() {
    let texts = ["a", "b", "c", "d", "e", "f"];
    let mut inline = KeyRefs::new();
    let mut spilled = KeyRefs::new();

    for part in &texts[..4] {
        inline.push(ValueRef::Text(part));
    }

    for part in texts {
        spilled.push(ValueRef::Text(part));
    }

    assert_eq!(written(&inline), texts[..4]);
    assert_eq!(written(&spilled), texts);
    assert_eq!(spilled.len(), 6);
    assert_eq!(
        spilled.into_owned(),
        texts.map(text).to_vec(),
        "owned in the same order"
    );
}

#[test]
fn a_refused_key_slices_into_its_error() {
    let refused: Result<KeyRefs<'_>, KeyError> = Err(KeyError::Arity {
        expected: 2,
        found: 1,
    });
    let accepted = key_refs::<i64, _>(&7_i64, 1);

    assert_eq!(
        KeyRefs::slice(&refused),
        Err(KeyError::Arity {
            expected: 2,
            found: 1
        })
    );
    assert!(matches!(KeyRefs::slice(&accepted), Ok([ValueRef::I64(7)])));
}
