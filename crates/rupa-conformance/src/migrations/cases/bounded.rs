use rupa::migrate::Planned;
use rupa::prelude::*;
use rupa::{DialectId, Value, VarBinary, VarChar, insert, raw, select};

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

/// Inserts raw values past the entity's length checks, and whether the
/// database accepted them.
fn add_unchecked<H: Harness>(h: &H, digest: Value, secret: Value, handle: Value) -> bool {
    let session = h.connect();

    wait!(
        h,
        raw()
            .sql("INSERT INTO credentials (digest, secret, handle) VALUES (")
            .bind_value(digest)
            .sql(", ")
            .bind_value(secret)
            .sql(", ")
            .bind_value(handle)
            .sql(")")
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

/// Values written past the entity's checks are refused by the database on
/// every dialect: MySQL's types carry their lengths, and PostgreSQL and
/// SQLite check them. SQLite stores any value in any column, so its byte
/// checks count the bytes of text too, and its text check counts characters.
/// MySQL's `BINARY(N)` pads a shorter value with zero bytes instead, so a
/// short `[u8; N]` written outside rupa reads back padded.
pub(super) fn case_oversized_values_are_refused_on_every_dialect<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_credentials))];
    let bytes = |bytes: &[u8]| Value::Bytes(bytes.to_vec());
    let text = |text: &str| Value::Text(text.to_owned());

    wait!(h, h.connect().apply(&catalog(&entries))).expect("bounded values on every dialect");

    assert!(
        !add_unchecked(h, bytes(&[1, 2, 3, 4]), bytes(&[0; 9]), text("raw")),
        "the secret is longer than eight bytes"
    );
    assert!(
        !add_unchecked(h, bytes(&[1, 2, 3, 4, 5]), bytes(&[1]), text("raw")),
        "the digest is not four bytes"
    );
    assert!(
        !add_unchecked(h, bytes(&[1, 2, 3, 4]), text("ééééé"), text("raw")),
        "five characters of text are ten bytes, longer than the secret"
    );
    assert!(
        !add_unchecked(h, bytes(&[1, 2, 3, 4]), bytes(&[1]), text(&"x".repeat(17))),
        "the handle is longer than sixteen characters"
    );
    assert_eq!(h.count("SELECT count(*) FROM credentials"), 0);

    assert!(
        add_unchecked(
            h,
            bytes(&[1, 2, 3, 4]),
            bytes(&[0; 8]),
            text(&"é".repeat(16))
        ),
        "values at their limits fit, and the handle is held to characters, not bytes"
    );

    if dialect(h) == DialectId::Sqlite {
        assert!(
            !add_unchecked(h, bytes(&[5, 6, 7, 8]), bytes(&[1]), bytes(&[b'x'; 17])),
            "a blob in the handle is held to sixteen bytes"
        );
    }

    let session = h.connect();
    let stored =
        wait!(h, select::<Credential>().all().execute(&session)).expect("the stored row decodes");

    assert_eq!(
        stored,
        [credential([1, 2, 3, 4], &[0; 8], &"é".repeat(16), None)]
    );

    let short_digest = add_unchecked(h, bytes(&[5, 6, 7]), bytes(&[2]), text("short"));

    if dialect(h) != DialectId::MySql {
        assert!(!short_digest, "the digest is shorter than four bytes");

        return;
    }

    assert!(short_digest, "MySQL pads a short BINARY value");

    let padded = wait!(
        h,
        select::<Credential>()
            .filter(Credential::DIGEST.eq([5, 6, 7, 0]))
            .all()
            .execute(&session)
    )
    .expect("the padded row decodes");

    assert_eq!(padded, [credential([5, 6, 7, 0], &[2], "short", None)]);
}
