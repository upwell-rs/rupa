//! Byte values given as ids and repository arguments, and lent from the
//! caller's buffers.

use std::sync::Mutex;

use rupa::core::prepared::Bound;

use super::watched::{Watch, Watched};
use super::*;

/// The address of every byte value a statement built once is run with.
#[derive(Default)]
struct Lent(Mutex<Vec<usize>>);

impl Watch for Lent {
    fn bound(&self, bound: &Bound<'_>) {
        self.0.lock().expect("unpoisoned").extend(
            bound
                .values()
                .iter()
                .filter_map(address)
                .map(|start| start as usize),
        );
    }
}

/// The addresses lent since the last call, in order.
fn take_lent(lends: &Watched<Lent>) -> Vec<usize> {
    std::mem::take(&mut lends.watch.0.lock().expect("unpoisoned"))
}

/// Where a buffer of `bytes` starts.
fn at(bytes: &[u8]) -> usize {
    bytes.as_ptr() as usize
}

/// Runs `call`, which must succeed, and takes the addresses it lent.
fn lent_by<T, E: std::fmt::Debug>(
    lends: &Watched<Lent>,
    call: impl FnOnce() -> Result<T, E>,
) -> Vec<usize> {
    call().expect("the call runs");

    take_lent(lends)
}

/// The same tests over an entity whose byte fields are `$field`.
macro_rules! repository {
    ($module:ident, [$($field:tt)+]) => {
        mod $module {
            use super::*;
            use crate::values::$module::Chunk;

            /// A chunk written from borrowed bytes.
            #[derive(Insertable)]
            #[insertable(entity = Chunk)]
            pub struct Put<'a> {
                key: &'a [u8],
                note: Option<&'a [u8]>,
            }

            /// A new note for a chunk, from borrowed bytes.
            #[derive(Updatable)]
            #[updatable(entity = Chunk)]
            pub struct Annotate<'a> {
                #[id]
                key: &'a [u8],
                note: Option<Option<&'a [u8]>>,
            }

            /// Chunks, by a key given in every form.
            #[repository]
            pub trait Chunks {
                #[query(insert)]
                fn add(&self, chunk: &Chunk) -> Result<bool, rupa::DatabaseError>;

                #[query(insert)]
                fn put(&self, put: &Put<'_>) -> Result<u64, rupa::DatabaseError>;

                #[query(update)]
                fn annotate(&self, patch: &Annotate<'_>) -> Result<u64, rupa::DatabaseError>;

                #[query(get)]
                fn by_slice(&self, key: &[u8]) -> Result<Option<Chunk>, rupa::DatabaseError>;

                #[query(get)]
                fn by_vec(&self, key: Vec<u8>) -> Result<Option<Chunk>, rupa::DatabaseError>;

                #[query(get)]
                fn by_bytes(&self, key: Bytes) -> Result<Option<Chunk>, rupa::DatabaseError>;

                #[query(get)]
                fn by_vec_ref(&self, key: &Vec<u8>) -> Result<Option<Chunk>, rupa::DatabaseError>;

                #[query(get)]
                fn by_bytes_ref(&self, key: &Bytes) -> Result<Option<Chunk>, rupa::DatabaseError>;

                #[query(filter = key == $key)]
                fn matching(&self, key: &[u8]) -> Result<Vec<Chunk>, rupa::DatabaseError>;

                #[query(filter = key == $key)]
                fn matching_vec(&self, key: Vec<u8>) -> Result<Vec<Chunk>, rupa::DatabaseError>;

                #[query(filter = key == $key)]
                fn matching_bytes(&self, key: Bytes) -> Result<Vec<Chunk>, rupa::DatabaseError>;

                #[query(delete, entity = Chunk)]
                fn remove(&self, key: &[u8]) -> Result<bool, rupa::DatabaseError>;
            }

            #[test]
            fn an_id_and_a_repository_argument_take_every_form() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let chunk = Chunk {
                    key: <$($field)+>::from(BODY.to_vec()),
                    note: None,
                };
                let db = holding(std::slice::from_ref(&chunk));
                let repo = ChunksRepo::new(&db);
                let got = [
                    get::<Chunk>(vec.as_slice()).execute(&db).expect("get runs"),
                    get::<Chunk>(&vec).execute(&db).expect("get runs"),
                    get::<Chunk>(&bytes).execute(&db).expect("get runs"),
                    repo.by_slice(&vec).expect("the query runs"),
                    repo.by_vec(vec.clone()).expect("the query runs"),
                    repo.by_bytes(bytes.clone()).expect("the query runs"),
                    repo.by_vec_ref(&vec).expect("the query runs"),
                    repo.by_bytes_ref(&bytes).expect("the query runs"),
                ];
                let matching = [
                    repo.matching(&vec).expect("the query runs"),
                    repo.matching_vec(vec.clone()).expect("the query runs"),
                    repo.matching_bytes(bytes).expect("the query runs"),
                ];

                assert!(
                    got.iter()
                        .all(|found| found.as_ref() == Some(&chunk)),
                    "{got:?}"
                );
                assert!(
                    matching
                        .iter()
                        .all(|found| found.as_slice() == std::slice::from_ref(&chunk)),
                    "{matching:?}"
                );
                assert!(repo.remove(&vec).expect("deletes"));
            }

            #[test]
            fn a_repository_method_lends_the_callers_buffers() {
                let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
                let note = vec![5_u8; 8];
                let chunk = Chunk {
                    key: <$($field)+>::from(vec![6_u8; 8]),
                    note: Some(<$($field)+>::from(vec![7_u8; 8])),
                };
                let (in_vec, in_bytes) = (at(&vec), at(&bytes));
                let mut db = MemoryDb::new();

                db.register::<Chunk>();

                let lends = Watched { db, watch: Lent::default() };
                let repo = ChunksRepo::new(&lends);

                let by_slice = lent_by(&lends, || repo.by_slice(&vec));
                let by_vec_ref = lent_by(&lends, || repo.by_vec_ref(&vec));
                let by_bytes_ref = lent_by(&lends, || repo.by_bytes_ref(&bytes));
                let matching = lent_by(&lends, || repo.matching(&vec));
                let moved = vec.clone();
                let in_moved = at(&moved);
                let matching_vec = lent_by(&lends, || repo.matching_vec(moved));
                let matching_bytes = lent_by(&lends, || repo.matching_bytes(bytes.clone()));
                let owned = vec.clone();
                let in_owned = at(&owned);
                let by_vec = lent_by(&lends, || repo.by_vec(owned));
                let by_bytes = lent_by(&lends, || repo.by_bytes(bytes.clone()));

                assert_eq!(
                    [by_slice, by_vec_ref, by_bytes_ref, matching, matching_bytes],
                    [[in_vec], [in_vec], [in_bytes], [in_vec], [in_bytes]]
                );
                assert_eq!(
                    (by_vec, by_bytes, matching_vec),
                    (vec![in_owned], vec![in_bytes], vec![in_moved])
                );

                let added = lent_by(&lends, || repo.add(&chunk));
                let put = lent_by(&lends, || {
                    repo.put(&Put { key: &vec, note: Some(&note) })
                });
                let mut annotated = lent_by(&lends, || {
                    repo.annotate(&Annotate { key: &vec, note: Some(Some(&note)) })
                });

                annotated.sort_unstable();

                let mut expected = [in_vec, at(&note)];

                expected.sort_unstable();

                assert_eq!(added, [at(&chunk.key), at(chunk.note.as_ref().expect("a note"))]);
                assert_eq!(put, [in_vec, at(&note)]);
                assert_eq!(annotated, expected);
            }
        }
    };
}

repository!(vec_fields, [Vec<u8>]);
repository!(bytes_fields, [Bytes]);
