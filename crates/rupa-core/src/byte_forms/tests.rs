//! Tests of the forms of a byte value: what is lent, moved and copied.

use super::*;
use crate::ScalarColumn;
use crate::expr::Expr;
use crate::key::key_refs;
use crate::prepared::Bind;

/// Bytes no other value holds, in a buffer of exactly their size.
fn buffer() -> Vec<u8> {
    vec![7; 32]
}

/// The address of the bytes `value` holds.
fn address(value: &Value) -> *const u8 {
    match value {
        Value::Bytes(bytes) => bytes.as_ptr(),
        other => panic!("expected bytes, got {other:?}"),
    }
}

/// The address of the bytes `key` lends as an id of type `Id`.
fn lent<Id, K: IdArg<Id> + ?Sized>(key: &K) -> *const u8 {
    let refs = key_refs::<Id, K>(key, 1).expect("a key the id holds");

    match refs.as_slice() {
        [ValueRef::Bytes(bytes)] => bytes.as_ptr(),
        other => panic!("expected lent bytes, got {other:?}"),
    }
}

/// Asserts that every form of `Id`'s key lends its own buffer.
macro_rules! assert_lends_every_form {
    ($id:ty) => {
        let (vec, bytes) = (buffer(), Bytes::from(buffer()));
        let slice: &[u8] = &vec;
        let owned = Cow::<[u8]>::Owned(buffer());

        assert_eq!(lent::<$id, [u8]>(slice), vec.as_ptr());
        assert_eq!(lent::<$id, &[u8]>(&slice), vec.as_ptr());
        assert_eq!(lent::<$id, Vec<u8>>(&vec), vec.as_ptr());
        assert_eq!(lent::<$id, &Vec<u8>>(&&vec), vec.as_ptr());
        assert_eq!(lent::<$id, Bytes>(&bytes), bytes.as_ptr());
        assert_eq!(lent::<$id, &Bytes>(&&bytes), bytes.as_ptr());
        assert_eq!(lent::<$id, Cow<[u8]>>(&Cow::Borrowed(slice)), vec.as_ptr());
        assert_eq!(lent::<$id, Cow<[u8]>>(&owned), owned.as_ptr());
    };
}

#[test]
fn a_key_of_any_form_lends_its_bytes() {
    assert_lends_every_form!(Vec<u8>);
    assert_lends_every_form!(Bytes);
    assert_lends_every_form!(VarBinary<32>);
    assert_lends_every_form!([u8; 32]);
}

#[test]
fn a_bounded_id_refuses_a_key_of_either_type_it_cannot_hold() {
    let (vec, bytes) = (buffer(), Bytes::from(buffer()));
    let too_long = Some(KeyError::Bytes(crate::BytesTooLong { max: 31, len: 32 }));
    let other_length = Some(KeyError::ByteLength {
        expected: 33,
        len: 32,
    });

    assert_eq!(key_refs::<VarBinary<31>, _>(&vec, 1).err(), too_long);
    assert_eq!(key_refs::<VarBinary<31>, _>(&bytes, 1).err(), too_long);
    assert_eq!(key_refs::<[u8; 33], _>(&vec, 1).err(), other_length);
    assert_eq!(key_refs::<[u8; 33], _>(&bytes, 1).err(), other_length);
}

/// The address of the bytes a field of type `T` holds.
trait Buffer: ScalarColumn {
    fn buffer(&self) -> *const u8;
}

impl Buffer for Vec<u8> {
    fn buffer(&self) -> *const u8 {
        self.as_ptr()
    }
}

impl Buffer for Bytes {
    fn buffer(&self) -> *const u8 {
        self.as_ptr()
    }
}

impl<T: Buffer> Buffer for Option<T> {
    fn buffer(&self) -> *const u8 {
        self.as_ref().expect("bytes").buffer()
    }
}

/// Decodes a value holding `buffer` and gives it back, by its address.
fn assert_keeps_its_buffer<T: Buffer>() {
    let value = Value::Bytes(buffer().into());
    let source = address(&value);

    let field = T::from_value(value).expect("bytes decode");
    let decoded = field.buffer();
    let again = field.into_value();

    assert_eq!(decoded, source, "decoding keeps the buffer");
    assert_eq!(address(&again), source, "binding by value keeps the buffer");
}

#[test]
fn decoding_and_binding_by_value_keep_the_buffer() {
    assert_keeps_its_buffer::<Vec<u8>>();
    assert_keeps_its_buffer::<Bytes>();
    assert_keeps_its_buffer::<Option<Vec<u8>>>();
    assert_keeps_its_buffer::<Option<Bytes>>();
}

#[test]
fn unshared_bytes_convert_back_in_place_and_shared_ones_are_copied() {
    let bytes = Bytes::from(buffer());
    let source = bytes.as_ptr();
    let shared = bytes.clone();

    let copied = Vec::<u8>::from_value(Value::Bytes(bytes)).expect("bytes decode");
    let kept = Vec::<u8>::from_value(Value::Bytes(shared)).expect("bytes decode");

    assert_ne!(copied.as_ptr(), source, "another value still holds them");
    assert_eq!(kept.as_ptr(), source, "the last holder keeps them");
    assert_eq!(copied, kept);
}

#[test]
fn an_owned_operand_moves_its_bytes() {
    let (vec, bytes) = (buffer(), Bytes::from(buffer()));
    let sources = [vec.as_ptr(), bytes.as_ptr(), bytes.as_ptr()];

    let nodes = [
        IntoExpr::<Bytes>::into_node(vec),
        IntoExpr::<Vec<u8>>::into_node(&bytes),
        IntoExpr::<Vec<u8>>::into_node(bytes),
    ];
    let moved = nodes.map(|node| match node {
        ExprNode::Value(value) => address(&value),
        other => panic!("expected a value, got {other:?}"),
    });

    assert_eq!(moved, sources);
}

/// The address of the bytes the value or constant node `expr` holds.
fn held<S>(expr: &Expr<impl ScalarColumn, S>) -> *const u8 {
    match expr.node() {
        ExprNode::Value(value) | ExprNode::Const(value) => address(value),
        other => panic!("expected a value, got {other:?}"),
    }
}

#[test]
fn bind_and_constant_move_their_bytes() {
    let (vec, bytes) = (buffer(), Bytes::from(buffer()));
    let sources = [vec.as_ptr(), bytes.as_ptr()];
    let (more, shared) = (buffer(), Bytes::from(buffer()));
    let constants = [more.as_ptr(), shared.as_ptr()];

    let bound = (crate::expr::bind(vec), crate::expr::bind(bytes));
    let fixed = (
        Expr::<_, Free>::constant(more),
        Expr::<_, Free>::constant(shared),
    );

    assert_eq!([held(&bound.0), held(&bound.1)], sources);
    assert_eq!([held(&fixed.0), held(&fixed.1)], constants);
}

#[test]
fn null_and_empty_bytes_stay_apart() {
    let empty = Value::Bytes(Bytes::new());

    assert_eq!(Some(Bytes::new()).to_value(), empty);
    assert_eq!(None::<Bytes>.to_value(), Value::Null(SqlType::Bytes));
    assert!(matches!(
        Option::<Bytes>::from_value(empty),
        Ok(Some(bytes)) if bytes.is_empty()
    ));
    assert!(matches!(
        Option::<Vec<u8>>::from_value(Value::Null(SqlType::Bytes)),
        Ok(None)
    ));
    assert!(Bytes::from_value(Value::Null(SqlType::Bytes)).is_err());
}

#[test]
fn an_argument_of_any_form_lends_its_bytes() {
    let (vec, bytes) = (buffer(), Bytes::from(buffer()));

    let lent = [vec.bind(), vec.as_slice().bind(), bytes.bind()].map(|value| match value {
        ValueRef::Bytes(bytes) => bytes.as_ptr(),
        other => panic!("expected lent bytes, got {other:?}"),
    });

    assert_eq!(lent, [vec.as_ptr(), vec.as_ptr(), bytes.as_ptr()]);
}
