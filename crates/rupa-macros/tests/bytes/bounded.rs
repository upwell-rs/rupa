//! Bounded and fixed-length byte columns.

use super::*;

/// Bounded and fixed-length bytes, compared and looked up.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "digests", get, insert)]
pub struct Digest {
    #[id]
    digest: [u8; 3],
    secret: VarBinary<8>,
}

#[test]
fn bounded_and_fixed_columns_compare_with_every_form() {
    let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
    let slice: &[u8] = &vec;

    let found = [
        Digest::DIGEST.eq(vec.clone()),
        Digest::DIGEST.eq(&vec),
        Digest::DIGEST.eq(bytes.clone()),
        Digest::DIGEST.eq(&bytes),
        Digest::DIGEST.eq(slice),
        Digest::DIGEST.eq(&slice),
        Digest::SECRET.eq(vec.clone()),
        Digest::SECRET.eq(&vec),
        Digest::SECRET.eq(bytes.clone()),
        Digest::SECRET.eq(&bytes),
        Digest::SECRET.eq(slice),
        Digest::SECRET.eq(&slice),
    ]
    .map(|condition| operand(condition.into_node()));

    assert!(found.iter().all(|value| *value == Some(body())));
}

#[repository]
pub trait Digests {
    #[query(get)]
    fn by_id(&self, digest: &Bytes) -> Result<Option<Digest>, rupa::DatabaseError>;

    #[query(filter = digest == $digest && secret == $secret)]
    fn owned(&self, digest: Bytes, secret: Vec<u8>) -> Result<Vec<Digest>, rupa::DatabaseError>;

    #[query(filter = digest == $digest && secret == $secret)]
    fn borrowed(
        &self,
        digest: &Vec<u8>,
        secret: &Bytes,
    ) -> Result<Vec<Digest>, rupa::DatabaseError>;
}

#[test]
fn bounded_and_fixed_columns_take_repository_arguments_of_every_form() {
    let (vec, bytes) = (BODY.to_vec(), Bytes::from(BODY.to_vec()));
    let row = Digest {
        digest: BODY,
        secret: VarBinary::try_from(bytes.clone()).expect("fits"),
    };
    let mut db = MemoryDb::new();

    db.register::<Digest>();
    insert::<Digest>()
        .value(&row)
        .affected()
        .execute(&db)
        .expect("inserts");

    let repo = DigestsRepo::new(&db);
    let expected = std::slice::from_ref(&row);

    assert_eq!(
        repo.by_id(&bytes).expect("the query runs").as_ref(),
        Some(&row)
    );
    assert_eq!(
        repo.borrowed(&vec, &bytes).expect("the query runs"),
        expected
    );
    assert_eq!(repo.owned(bytes, vec).expect("the query runs"), expected);
}
