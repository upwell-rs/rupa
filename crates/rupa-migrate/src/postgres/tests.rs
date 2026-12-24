use rupa_core::__deps::bytes::Bytes;
use rupa_core::dialect::DialectId;
use rupa_core::schema::{ClassSupport, Gin, Gist, IndexableWith, OpClass};

use super::*;
use crate::{Engine, Operation, Plan};

#[test]
fn extension_names_are_plain_lowercase_names() {
    for valid in ["pg_trgm", "btree_gist", "a", "x1_", "uuid-ossp", "pg-trgm"] {
        assert_eq!(Extension::try_new(valid).map(Extension::name), Ok(valid));
    }

    for invalid in [
        "",
        "PgTrgm",
        "1ext",
        "1-ext",
        "pg_trgm\"; DROP TABLE x; --",
        "uuid\"-ossp",
        "ext name",
        "ext.name",
    ] {
        assert_eq!(Extension::try_new(invalid), Err(InvalidExtension(invalid)));
    }

    const LONGEST: &str = "abcdefghijklmnopqrstuvwxyz_abcdefghijklmnopqrstuvwxyz_0123456789";

    assert_eq!(LONGEST.len(), 64);
    assert!(Extension::try_new(LONGEST).is_err());
    assert!(Extension::try_new(&LONGEST[1..]).is_ok());
}

#[test]
fn a_hyphenated_name_is_written_quoted() {
    let plan = Plan::new().create_extension(Extension::new("uuid-ossp"));

    assert_eq!(
        plan.operations(),
        [Operation::Native {
            engine: Engine::Postgres,
            sql: r#"CREATE EXTENSION IF NOT EXISTS "uuid-ossp""#.into(),
        }]
    );
}

#[test]
#[should_panic(expected = "invalid PostgreSQL extension name")]
fn new_refuses_an_invalid_name() {
    let _ = Extension::new("Bad Name");
}

#[test]
fn extension_steps_are_native_postgres_operations() {
    let plan = Plan::new()
        .create_extension(Extension::PG_TRGM)
        .drop_extension(Extension::BTREE_GIST);

    assert_eq!(
        plan.operations(),
        [
            Operation::Native {
                engine: Engine::Postgres,
                sql: r#"CREATE EXTENSION IF NOT EXISTS "pg_trgm""#.into(),
            },
            Operation::Native {
                engine: Engine::Postgres,
                sql: r#"DROP EXTENSION IF EXISTS "btree_gist""#.into(),
            },
        ]
    );
}

#[test]
fn built_in_classes_declare_their_kind_extension_and_dialects() {
    let trgm = <TrgmOps as OpClass<Gin>>::CLASS;

    assert_eq!((trgm.name, trgm.kind), ("gin_trgm_ops", "gin"));
    assert_eq!(trgm.extension, Some("pg_trgm"));
    assert_eq!(
        trgm.support(DialectId::Postgres),
        ClassSupport::Named("gin_trgm_ops")
    );
    assert!(matches!(
        trgm.support(DialectId::MySql),
        ClassSupport::Unsupported(_)
    ));
    assert_eq!(<TrgmOps as OpClass<Gist>>::CLASS.kind, "gist");
    assert_eq!(JsonbPathOps::CLASS.extension, None);
    assert_eq!(BtreeGist::CLASS.extension, Some("btree_gist"));
    assert_eq!(
        BtreeGist::CLASS.support(DialectId::Postgres),
        ClassSupport::Default
    );
    assert!(matches!(
        BtreeGist::CLASS.support(DialectId::Memory),
        ClassSupport::Unsupported(_)
    ));
}

/// Compiles only for a type `btree_gist` indexes.
fn assert_btree_gist<T: IndexableWith<BtreeGist>>() {}

#[test]
fn btree_gist_indexes_either_byte_type_plain_and_nullable() {
    assert_btree_gist::<Vec<u8>>();
    assert_btree_gist::<Option<Vec<u8>>>();
    assert_btree_gist::<Bytes>();
    assert_btree_gist::<Option<Bytes>>();
}
