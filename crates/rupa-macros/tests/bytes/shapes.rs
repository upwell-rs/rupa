//! The fields of write shapes and filters, and shapes converted from an
//! entity.

use super::*;

/// Every value `condition` compares with, in its order.
fn operands(condition: ExprNode, found: &mut Vec<Value>) {
    match condition {
        ExprNode::Binary(BinOp::And, left, right) => {
            operands(*left, found);
            operands(*right, found);
        }
        other => found.extend(operand(other)),
    }
}

/// The same tests over an entity whose byte fields are `$field`, with
/// `$other` the other byte type.
macro_rules! shapes {
    ($module:ident, [$($field:tt)+], [$($other:tt)+]) => {
        mod $module {
            use super::*;

            /// Six fields, one for each form a shape gives, and six nullable
            /// ones.
            #[derive(Debug, Clone, PartialEq, Entity)]
            #[entity(table = "files", get, insert, update, update_columns, delete)]
            pub struct File {
                #[id]
                id: i64,
                vec: $($field)+,
                bytes: $($field)+,
                vec_ref: $($field)+,
                bytes_ref: $($field)+,
                slice: $($field)+,
                cow: $($field)+,
                some_vec: Option<$($field)+>,
                some_bytes: Option<$($field)+>,
                some_vec_ref: Option<$($field)+>,
                some_bytes_ref: Option<$($field)+>,
                some_slice: Option<$($field)+>,
                some_cow: Option<$($field)+>,
            }

            #[derive(Insertable)]
            #[insertable(entity = File)]
            struct NewFile<'a> {
                id: i64,
                vec: Vec<u8>,
                bytes: Bytes,
                vec_ref: &'a Vec<u8>,
                bytes_ref: &'a Bytes,
                slice: &'a [u8],
                cow: Cow<'a, [u8]>,
                some_vec: Option<Vec<u8>>,
                some_bytes: Option<Bytes>,
                some_vec_ref: Option<&'a Vec<u8>>,
                some_bytes_ref: Option<&'a Bytes>,
                some_slice: Option<&'a [u8]>,
                some_cow: Option<Cow<'a, [u8]>>,
            }

            #[derive(Updatable)]
            #[updatable(entity = File)]
            struct Patch<'a> {
                #[id]
                id: i64,
                vec: Option<Vec<u8>>,
                bytes: Option<Bytes>,
                vec_ref: Option<&'a Vec<u8>>,
                bytes_ref: Option<&'a Bytes>,
                slice: Option<&'a [u8]>,
                cow: Option<Cow<'a, [u8]>>,
                some_vec: Option<Option<Vec<u8>>>,
                some_bytes: Option<Option<Bytes>>,
                some_vec_ref: Option<Option<&'a Vec<u8>>>,
                some_bytes_ref: Option<Option<&'a Bytes>>,
                some_slice: Option<Option<&'a [u8]>>,
                some_cow: Option<Option<Cow<'a, [u8]>>>,
            }

            #[derive(Filter)]
            #[filter(entity = File)]
            struct Matching<'a> {
                #[filter(eq = vec)]
                vec: Vec<u8>,
                #[filter(eq = vec)]
                bytes: Bytes,
                #[filter(eq = vec)]
                vec_ref: &'a Vec<u8>,
                #[filter(eq = vec)]
                bytes_ref: &'a Bytes,
                #[filter(eq = vec)]
                slice: &'a [u8],
                #[filter(eq = vec)]
                cow: Cow<'a, [u8]>,
                #[filter(eq = some_vec)]
                some_vec: Option<Vec<u8>>,
                #[filter(eq = some_vec)]
                some_bytes: Option<Bytes>,
                #[filter(eq = some_vec)]
                some_vec_ref: Option<&'a Vec<u8>>,
                #[filter(eq = some_vec)]
                some_bytes_ref: Option<&'a Bytes>,
                #[filter(eq = some_vec)]
                some_slice: Option<&'a [u8]>,
                #[filter(eq = some_vec)]
                some_cow: Option<Cow<'a, [u8]>>,
            }

            /// Borrowed from the entity in each form that can be.
            #[derive(Insertable)]
            #[insertable(entity = File, from)]
            struct Lent<'a> {
                id: i64,
                vec: &'a [u8],
                bytes: Cow<'a, [u8]>,
                vec_ref: &'a $($field)+,
                bytes_ref: Cow<'a, $($field)+>,
                slice: &'a [u8],
                cow: &'a [u8],
                some_vec: Option<&'a [u8]>,
                some_bytes: Option<Cow<'a, [u8]>>,
                some_vec_ref: Option<&'a $($field)+>,
                some_bytes_ref: Option<&'a [u8]>,
                some_slice: Option<&'a [u8]>,
                some_cow: Option<&'a [u8]>,
            }

            /// Moved out of an owned entity, into either type.
            #[derive(Insertable)]
            #[insertable(entity = File, from)]
            struct Moved {
                id: i64,
                vec: Vec<u8>,
                bytes: Bytes,
                vec_ref: $($field)+,
                bytes_ref: $($other)+,
                slice: $($field)+,
                cow: $($field)+,
                some_vec: Option<Vec<u8>>,
                some_bytes: Option<Bytes>,
                some_vec_ref: Option<$($field)+>,
                some_bytes_ref: Option<$($other)+>,
                some_slice: Option<$($field)+>,
                some_cow: Option<$($field)+>,
            }

            fn file() -> File {
                let field = || <$($field)+>::from(BODY.to_vec());

                File {
                    id: 1,
                    vec: field(),
                    bytes: field(),
                    vec_ref: field(),
                    bytes_ref: field(),
                    slice: field(),
                    cow: field(),
                    some_vec: Some(field()),
                    some_bytes: Some(field()),
                    some_vec_ref: Some(field()),
                    some_bytes_ref: Some(field()),
                    some_slice: Some(field()),
                    some_cow: Some(field()),
                }
            }

            /// The address of every byte value a shape lends, `None` for one
            /// that is made for the call.
            fn lent<'v>(values: impl Iterator<Item = ValueRef<'v>>) -> Vec<Option<*const u8>> {
                values
                    .skip(1)
                    .map(|value| match value {
                        ValueRef::Bytes(bytes) => Some(bytes.as_ptr()),
                        _ => None,
                    })
                    .collect()
            }

            fn owned<'v>(values: impl Iterator<Item = ValueRef<'v>>) -> Vec<Value> {
                values.map(ValueRef::into_value).collect()
            }

            #[test]
            fn an_insert_shape_takes_and_lends_every_form() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let shape = NewFile {
                    id: 1,
                    vec: vec.clone(),
                    bytes: bytes.clone(),
                    vec_ref: &vec,
                    bytes_ref: &bytes,
                    slice: &vec,
                    cow: Cow::Borrowed(&vec),
                    some_vec: Some(vec.clone()),
                    some_bytes: Some(bytes.clone()),
                    some_vec_ref: Some(&vec),
                    some_bytes_ref: Some(&bytes),
                    some_slice: Some(&vec),
                    some_cow: Some(Cow::Borrowed(&vec)),
                };
                let (source, shared) = (Some(vec.as_ptr()), Some(bytes.as_ptr()));

                assert_eq!(
                    owned(shape.insert_values()),
                    owned(file().insert_values()),
                    "every form writes the entity's own values"
                );
                assert_eq!(
                    lent(shape.insert_values()),
                    [
                        Some(shape.vec.as_ptr()),
                        shared,
                        source,
                        shared,
                        source,
                        source,
                        shape.some_vec.as_ref().map(|v| v.as_ptr()),
                        shared,
                        source,
                        shared,
                        source,
                        source,
                    ],
                    "no form is copied"
                );
            }

            #[test]
            fn an_absent_nullable_form_writes_a_null_of_bytes() {
                let (vec, bytes) = (Vec::new(), Bytes::new());
                let shape = NewFile {
                    id: 1,
                    vec: Vec::new(),
                    bytes: Bytes::new(),
                    vec_ref: &vec,
                    bytes_ref: &bytes,
                    slice: &[],
                    cow: Cow::Borrowed(&[]),
                    some_vec: None,
                    some_bytes: None,
                    some_vec_ref: None,
                    some_bytes_ref: None,
                    some_slice: None,
                    some_cow: None,
                };

                let values: Vec<_> = shape.insert_values().skip(1).collect();

                assert_eq!(values[..6], [const { ValueRef::Bytes(&[]) }; 6]);
                assert_eq!(values[6..], [const { ValueRef::Null(SqlType::Bytes) }; 6]);
            }

            #[test]
            fn a_patch_takes_and_lends_every_form() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let patch = Patch {
                    id: 1,
                    vec: Some(vec.clone()),
                    bytes: Some(bytes.clone()),
                    vec_ref: Some(&vec),
                    bytes_ref: Some(&bytes),
                    slice: Some(&vec),
                    cow: Some(Cow::Borrowed(&vec)),
                    some_vec: Some(Some(vec.clone())),
                    some_bytes: Some(Some(bytes.clone())),
                    some_vec_ref: Some(Some(&vec)),
                    some_bytes_ref: Some(Some(&bytes)),
                    some_slice: Some(Some(&vec)),
                    some_cow: Some(Some(Cow::Borrowed(&vec))),
                };

                let values: Vec<_> = patch.update_values().collect();

                assert_eq!(values.len(), 12);
                assert!(
                    values
                        .iter()
                        .all(|value| *value == Some(ValueRef::Bytes(&BODY)))
                );
            }

            #[test]
            fn a_patch_sets_an_absent_nullable_form_to_null() {
                let vec = BODY.to_vec();
                let patch = Patch {
                    id: 1,
                    vec: Some(vec.clone()),
                    bytes: None,
                    vec_ref: None,
                    bytes_ref: None,
                    slice: None,
                    cow: None,
                    some_vec: Some(None),
                    some_bytes: Some(None),
                    some_vec_ref: Some(None),
                    some_bytes_ref: Some(None),
                    some_slice: Some(None),
                    some_cow: Some(None),
                };

                let values: Vec<_> = patch.update_values().collect();

                assert_eq!(values.len(), 12);
                assert_eq!(values[0], Some(ValueRef::Bytes(&BODY)));
                assert_eq!(values[1..6], [const { None }; 5]);
                assert_eq!(
                    values[6..],
                    [const { Some(ValueRef::Null(SqlType::Bytes)) }; 6]
                );
            }

            #[test]
            fn a_filter_shape_compares_every_form() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let filter = Matching {
                    vec: vec.clone(),
                    bytes: bytes.clone(),
                    vec_ref: &vec,
                    bytes_ref: &bytes,
                    slice: &vec,
                    cow: Cow::Borrowed(&vec),
                    some_vec: Some(vec.clone()),
                    some_bytes: Some(bytes.clone()),
                    some_vec_ref: Some(&vec),
                    some_bytes_ref: Some(&bytes),
                    some_slice: Some(&vec),
                    some_cow: Some(Cow::Borrowed(&vec)),
                };
                let mut found = Vec::new();

                operands(filter.condition().into_node(), &mut found);

                assert_eq!(found, vec![body(); 12]);
            }

            #[test]
            fn a_shape_borrows_its_entitys_bytes() {
                let file = file();

                let shape = Lent::from(&file);

                assert_eq!(
                    lent(shape.insert_values()),
                    lent(file.insert_values()),
                    "each field is the entity's own buffer"
                );
                assert_eq!(owned(shape.insert_values()), owned(file.insert_values()));
            }

            #[test]
            fn a_shape_takes_its_entitys_bytes_into_either_type() {
                let file = file();
                let expected = owned(file.insert_values());
                let buffers = lent(file.insert_values());

                let shape = Moved::from(file);

                assert_eq!(owned(shape.insert_values()), expected);
                assert_eq!(
                    lent(shape.insert_values()),
                    buffers,
                    "each buffer is moved, not copied"
                );
            }

            #[test]
            fn a_byte_field_is_a_byte_column() {
                assert!(File::COLUMNS[1..].iter().all(|column| column.column_type == ColumnType::Bytes));
            }
        }
    };
}

shapes!(vec_fields, [Vec<u8>], [Bytes]);
shapes!(bytes_fields, [Bytes], [Vec<u8>]);
