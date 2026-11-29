use rupa::migrate::Planned;
use rupa::prelude::*;
use rupa::{DialectId, VarBinary, VarChar, insert, raw, select};

use super::support::{dialect, planned};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{Credential, Plans, create_credentials};

fn credential(digest: [u8; 4], secret: &[u8], handle: &str, salt: Option<&[u8]>) -> Credential {
    Credential {
        digest,
        secret: VarBinary::new(secret).expect("a short secret"),
        handle: VarChar::new(handle).expect("a short handle"),
        salt: salt.map(|salt| VarBinary::new(salt).expect("a short salt")),
    }
}

/// Inserts one credential on its own connection, and whether the database
/// accepted it.
fn add<H: Harness>(h: &H, row: &Credential) -> bool {
    let session = h.connect();

    wait!(
        h,
        insert::<Credential>()
            .values(std::slice::from_ref(row))
            .affected()
            .execute(&session)
    )
    .is_ok()
}

/// Inserts raw bytes past the entity's length checks, and whether the
/// database accepted them.
fn add_unchecked<H: Harness>(h: &H, digest: Vec<u8>, secret: Vec<u8>) -> bool {
    let session = h.connect();

    wait!(
        h,
        raw()
            .sql("INSERT INTO credentials (digest, secret, handle) VALUES (")
            .bind(digest)
            .sql(", ")
            .bind(secret)
            .sql(", 'raw')")
            .execute::<u64>()
            .execute(&session)
    )
    .is_ok()
}

/// Keys, unique indexes and values of bounded and fixed-length bytes work on
/// every dialect, MySQL included: values round-trip byte for byte, compare
/// with plain bytes and text, and the unique indexes are enforced.
pub(super) fn case_bounded_bytes_key_index_and_round_trip_on_every_dialect<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_credentials))];
    let first = credential([0xde, 0xad, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 0], "héllo", None);
    let second = credential([1, 2, 3, 4], &[9], "ada", Some(&[7, 0]));
    let same_secret = credential([5, 6, 7, 8], &[9], "grace", None);
    let same_digest_and_handle = credential([1, 2, 3, 4], &[8], "ada", None);

    wait!(h, h.connect().apply(&catalog(&entries)))
        .expect("bounded bytes key and index on every dialect");

    assert!(add(h, &first));
    assert!(add(h, &second));
    assert!(!add(h, &same_secret), "the secret index is unique");
    assert!(
        !add(h, &same_digest_and_handle),
        "the digest is the key, and the digest and handle index is unique"
    );

    let session = h.connect();
    let all = wait!(
        h,
        select::<Credential>()
            .order_by(Credential::DIGEST.asc())
            .all()
            .execute(&session)
    )
    .expect("bounded values decode");
    let by_digest = wait!(
        h,
        select::<Credential>()
            .filter(Credential::DIGEST.eq([0xde, 0xad, 0, 0]))
            .all()
            .execute(&session)
    )
    .expect("a fixed-length filter");
    let by_secret = wait!(
        h,
        select::<Credential>()
            .filter(Credential::SECRET.eq(&[9u8][..]))
            .all()
            .execute(&session)
    )
    .expect("a bounded bytes filter");
    let by_handle = wait!(
        h,
        select::<Credential>()
            .filter(Credential::HANDLE.eq("héllo"))
            .all()
            .execute(&session)
    )
    .expect("a bounded text filter");
    let by_long_handle = wait!(
        h,
        select::<Credential>()
            .filter(Credential::HANDLE.eq("longer than any sixteen-character handle"))
            .all()
            .execute(&session)
    )
    .expect("a comparison is not held to the column's length");

    assert_eq!(by_digest, std::slice::from_ref(&first));
    assert_eq!(by_secret, std::slice::from_ref(&second));
    assert_eq!(by_handle, std::slice::from_ref(&first));
    assert!(by_long_handle.is_empty());
    assert_eq!(all, [second, first]);
}

/// Bytes written past the entity's checks are refused by PostgreSQL's length
/// check and MySQL's binary types. SQLite has no length types, so it stores
/// them and the entity refuses to decode them.
pub(super) fn case_oversized_bytes_are_refused_or_fail_to_decode<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_credentials))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("bounded bytes on every dialect");

    let long_secret = add_unchecked(h, vec![1, 2, 3, 4], vec![0; 9]);
    let long_digest = add_unchecked(h, vec![1, 2, 3, 4, 5], vec![1]);

    if dialect(h) != DialectId::Sqlite {
        assert!(!long_secret, "the secret is longer than eight bytes");
        assert!(!long_digest, "the digest is not four bytes");
        assert_eq!(h.count("SELECT count(*) FROM credentials"), 0);

        return;
    }

    assert!(long_secret && long_digest, "SQLite stores any blob");

    let session = h.connect();
    let decoded = wait!(h, select::<Credential>().all().execute(&session));

    assert!(decoded.is_err(), "{decoded:?}");
}
