//! Keys and namespaces.

use bytes::Bytes;

use super::*;

#[test]
fn fnv1a64_matches_the_published_vectors() {
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

/// Other services compute these keys; they must never change.
#[test]
fn keys_hash_to_pinned_engine_keys() {
    let cases: [(LockKey, u64, (i32, i32), &str); 4] = [
        (
            STACK.key(42),
            0xefaa_de46_aa83_eb0b,
            (-274_014_650, -1_434_195_189),
            "stack:efaade46aa83eb0b",
        ),
        (
            STACK.key(-7_i32),
            0xef56_5146_aa3c_6e75,
            (-279_555_770, -1_438_880_139),
            "stack:ef565146aa3c6e75",
        ),
        (
            LockNamespace::new("billing.invoice").key("2026-11"),
            0x3750_9310_f9da_755a,
            (928_027_408, -103_123_622),
            "billing.invoice:37509310f9da755a",
        ),
        (
            LockNamespace::new("_app").key(""),
            0x1a2f_37f1_6345_449f,
            (439_302_129, 1_665_483_935),
            "_app:1a2f37f16345449f",
        ),
    ];

    for (key, hash, pg, mysql) in cases {
        assert_eq!(key.hash(), hash, "{key}");
        assert_eq!(key.pg_keys(), pg, "{key}");
        assert_eq!(key.mysql_name(), mysql, "{key}");
    }
}

#[test]
fn key_hash_is_fnv1a64_of_namespace_nul_value() {
    let key = STACK.key("abc");

    assert_eq!(key.hash(), fnv1a64(b"stack\0abc"));
}

#[test]
fn values_hash_as_their_text() {
    assert_eq!(STACK.key(42_u8), STACK.key("42"));
    assert_eq!(STACK.key(42_i64), STACK.key(String::from("42")));
    assert_eq!(STACK.key(-1_i16), STACK.key("-1"));
    assert_eq!(STACK.key(b"42".as_slice()), STACK.key("42"));
    assert_eq!(STACK.key(Bytes::from_static(b"42")), STACK.key("42"));
    assert_ne!(STACK.key(42), LockNamespace::new("stacks").key(42));
    assert_ne!(
        LockNamespace::new("ab").key("c"),
        LockNamespace::new("a").key("bc"),
        "the zero byte separates namespace and value"
    );
}

#[test]
fn bytes_hash_as_a_vec_of_the_same_bytes() {
    let bytes = [0, 255, 7, 0];

    assert_eq!(
        STACK.key(Bytes::copy_from_slice(&bytes)),
        STACK.key(bytes.to_vec())
    );
    assert_ne!(
        STACK.key(Bytes::from_static(b"a")),
        STACK.key(Bytes::from_static(b"b"))
    );
}

#[cfg(feature = "uuid")]
#[test]
fn uuids_hash_as_lowercase_hyphenated_text() {
    let id = uuid::Uuid::parse_str("67E55044-10B1-426F-9247-BB680E5FE0C8").expect("a uuid");
    let key = STACK.key(id);

    assert_eq!(key, STACK.key("67e55044-10b1-426f-9247-bb680e5fe0c8"));
    assert_eq!(key.hash(), 0xdbe9_9783_b26a_5b19);
}

#[test]
fn namespaces_are_validated() {
    let longest = "a".repeat(MAX_NAMESPACE_LEN);
    let longest: &'static str = longest.leak();
    let too_long: &'static str = format!("{longest}a").leak();

    for (name, expected) in [
        ("stack", Ok(())),
        ("_private", Ok(())),
        ("billing.invoice-v2", Ok(())),
        (longest, Ok(())),
        ("", Err(NamespaceError::Length)),
        (too_long, Err(NamespaceError::Length)),
        ("Stack", Err(NamespaceError::Character)),
        ("1stack", Err(NamespaceError::Character)),
        (".stack", Err(NamespaceError::Character)),
        ("st:ack", Err(NamespaceError::Character)),
        ("st\0ack", Err(NamespaceError::Character)),
        ("_rupa_migrations", Err(NamespaceError::Reserved)),
        ("_rupa", Ok(())),
    ] {
        assert_eq!(
            LockNamespace::try_new(name).map(|_| ()),
            expected,
            "{name:?}"
        );
    }
}

#[test]
fn mysql_names_fit_mysql() {
    let namespace: &'static str = "a".repeat(MAX_NAMESPACE_LEN).leak();
    let name = LockNamespace::new(namespace).key(u128::MAX).mysql_name();

    assert!(name.len() <= 64, "{name} has {} characters", name.len());
}
