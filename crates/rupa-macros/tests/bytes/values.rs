//! Values given to `set`, to comparisons and to list filters, and read back
//! through a model.

use super::*;

/// The values an `UPDATE` sets.
fn assigned(statement: &Statement) -> Vec<Value> {
    let Statement::Update(update) = statement else {
        return Vec::new();
    };

    update
        .set
        .iter()
        .filter_map(|(_, node)| match node {
            ExprNode::Value(value) => Some(value.clone()),
            _ => None,
        })
        .collect()
}

/// The values of every list `condition` tests membership of, in its order.
fn lists_of(condition: ExprNode) -> Vec<Vec<Value>> {
    leaves(condition)
        .into_iter()
        .filter_map(|leaf| match leaf {
            ExprNode::In { list, .. } => Some(
                list.into_iter()
                    .filter_map(|node| match node {
                        ExprNode::Value(value) => Some(value),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// The same tests over an entity whose byte fields are `$field`.
macro_rules! values {
    ($module:ident, [$($field:tt)+]) => {
        pub mod $module {
            use super::*;

            /// Named by its bytes, with a nullable field of them.
            #[derive(Debug, Clone, PartialEq, Entity)]
            #[entity(table = "chunks", get, insert, update_columns, delete)]
            pub struct Chunk {
                #[id]
                pub key: $($field)+,
                pub note: Option<$($field)+>,
            }

            /// A chunk read as a model, in the entity's byte type.
            #[derive(Debug, Clone, PartialEq, Model)]
            #[model(entity = Chunk)]
            pub struct Read {
                key: $($field)+,
                note: Option<$($field)+>,
            }

            /// A chunk's key in every list form a filter takes.
            #[derive(Filter)]
            #[filter(entity = Chunk)]
            struct AnyOf<'a> {
                #[filter(is_in = key)]
                vecs: Vec<Vec<u8>>,
                #[filter(is_in = key)]
                bytes: Vec<Bytes>,
                #[filter(is_in = key)]
                refs: Vec<&'a [u8]>,
                #[filter(is_in = key)]
                slice: &'a [Bytes],
                #[filter(is_in = key)]
                array: [Vec<u8>; 1],
                #[filter(is_in = key)]
                optional: Option<Vec<Bytes>>,
                #[filter(is_in = key)]
                absent: Option<Vec<Vec<u8>>>,
                #[filter(is_in = note)]
                noted: Vec<Bytes>,
            }

            #[test]
            fn set_takes_every_form() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let slice: &[u8] = &vec;

                let statement = update::<Chunk>()
                    .set(Chunk::KEY, &vec)
                    .set(Chunk::KEY, &bytes)
                    .set(Chunk::KEY, slice)
                    .set(Chunk::KEY, &slice)
                    .set(Chunk::KEY, &&vec)
                    .set(Chunk::KEY, &&bytes)
                    .set(Chunk::NOTE, &vec)
                    .set(Chunk::NOTE, &bytes)
                    .set(Chunk::NOTE, slice)
                    .set(Chunk::NOTE, &slice)
                    .set(Chunk::NOTE, &&vec)
                    .set(Chunk::NOTE, &&bytes)
                    .set(Chunk::NOTE, &Some(<$($field)+>::from(BODY.to_vec())))
                    .set(Chunk::NOTE, &None)
                    .filter(Chunk::KEY.eq(slice))
                    .affected();
                let mut expected = vec![body(); 13];
                expected.push(Value::Null(SqlType::Bytes));

                assert_eq!(assigned(statement.statement()), expected);
            }

            #[test]
            fn a_comparison_takes_every_form() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let slice: &[u8] = &vec;

                let found = [
                    Chunk::KEY.eq(&vec),
                    Chunk::KEY.eq(&bytes),
                    Chunk::KEY.eq(slice),
                    Chunk::KEY.eq(&slice),
                    Chunk::NOTE.eq(&vec),
                    Chunk::NOTE.eq(&bytes),
                    Chunk::NOTE.eq(slice),
                    Chunk::NOTE.eq(vec.clone()),
                    Chunk::NOTE.eq(bytes.clone()),
                    Chunk::KEY.eq(vec.clone()),
                    Chunk::KEY.eq(bytes.clone()),
                ]
                .map(|condition| operand(condition.into_node()));
                let listed = Chunk::KEY.in_([vec.as_slice(), &bytes]).into_node();

                assert!(found.iter().all(|value| *value == Some(body())));
                assert!(
                    matches!(listed, ExprNode::In { ref list, .. }
                        if *list == [ExprNode::Value(body()), ExprNode::Value(body())]),
                    "{listed:?}"
                );
            }

            #[test]
            fn a_model_reads_a_byte_column_plain_and_nullable() {
                let (plain, noted) = (
                    Chunk {
                        key: <$($field)+>::from(BODY.to_vec()),
                        note: None,
                    },
                    Chunk {
                        key: <$($field)+>::from(vec![9]),
                        note: Some(<$($field)+>::from(BODY.to_vec())),
                    },
                );
                let chunks = [plain, noted];
                let db = holding(&chunks);
                let mut read = select::<Read>().all().execute(&db).expect("reads");
                let [plain, noted] = chunks;

                read.sort_by(|a, b| a.key.len().cmp(&b.key.len()));

                assert_eq!(
                    read,
                    [
                        Read { key: noted.key, note: noted.note },
                        Read { key: plain.key, note: None },
                    ]
                );
            }

            #[test]
            fn a_list_filter_takes_every_form_of_bytes() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let filter = AnyOf {
                    vecs: vec![vec.clone()],
                    bytes: vec![bytes.clone()],
                    refs: vec![&vec],
                    slice: std::slice::from_ref(&bytes),
                    array: [vec.clone()],
                    optional: Some(vec![bytes.clone()]),
                    absent: None,
                    noted: vec![bytes.clone()],
                };
                let lists = lists_of(filter.condition().into_node());

                assert_eq!(lists, vec![vec![body()]; 7]);
            }
        }
    };
}

values!(vec_fields, [Vec<u8>]);
values!(bytes_fields, [Bytes]);
