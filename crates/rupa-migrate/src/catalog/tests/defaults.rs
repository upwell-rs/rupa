//! The checksums of column defaults.

use rupa_core::Value;
use rupa_core::schema::{ColumnDef, ColumnDefault, ColumnType, SchemaOp};
use sha2::{Digest, Sha256};

use super::plans::{NOTES, assert_distinct_digests, notes, plan_digest};
use super::*;

fn created_at(default: ColumnDefault) -> Plan {
    Plan::new().create_table(
        notes().column(ColumnDef::new("created_at", ColumnType::TimestampTz).default(default)),
    )
}

/// As [`schema_encoding_is_stable`], for a default in SQL. An applied
/// migration may change it to a verbatim one.
#[test]
fn an_sql_default_keeps_its_checksum_and_has_it_verbatim() {
    let raw = plan_digest(|| created_at(ColumnDefault::Sql("CURRENT_TIMESTAMP")));
    let verbatim = plan_digest(|| created_at(ColumnDefault::Verbatim("CURRENT_TIMESTAMP")));

    assert_eq!(
        raw.to_string(),
        "004b6fb9efa2f98b5d5ac7b526cc7691339485c90fd3c5457ddd1737a90202df"
    );
    assert_eq!(raw, verbatim);
}

#[test]
fn a_default_of_now_is_no_sql_in_the_checksum() {
    assert_distinct_digests(
        &[
            || created_at(ColumnDefault::Now),
            || created_at(ColumnDefault::Sql("now")),
            || created_at(ColumnDefault::Sql("(now())")),
            || created_at(ColumnDefault::Sql("")),
        ],
        "a default of now has a tag of its own",
    );
}

#[test]
fn json_defaults_are_checksummed_canonically() {
    let mut first = serde_json::Map::new();
    let mut second = serde_json::Map::new();

    first.insert("a".into(), serde_json::json!(1));
    first.insert("b".into(), serde_json::json!([true, null, 2.5]));
    second.insert("b".into(), serde_json::json!([true, null, 2.5]));
    second.insert("a".into(), serde_json::json!(1));

    let encode = |json: serde_json::Map<String, serde_json::Value>| {
        let mut hash = Sha256::new();

        encode::Encoder::new(&mut hash, None).schema(&SchemaOp::AddColumn {
            table: NOTES,
            column: ColumnDef::new("settings", ColumnType::Json)
                .default(ColumnDefault::Value(Value::Json(json.into()))),
        });

        hash.finalize()
    };

    assert_eq!(
        encode(first),
        encode(second),
        "key order is not part of a JSON default's identity"
    );
}
