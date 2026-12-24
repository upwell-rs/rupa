//! JSON columns: `Json<T>` and `#[column(json)]` describe the same table,
//! indexes and checksums, those of the literal definition.

use rupa_core::ir::TableRef;
use rupa_core::schema::{
    BTree, ColumnDef, ColumnType, Gin, Hash, Index, IndexColumn, IndexKind, Table,
};
use rupa_core::{Json, Relation};

use super::plans::plan_digest;
use super::*;
use crate::postgres::JsonbPathOps;

rupa_macros::table!(
    /// JSON columns written as `Json<T>`.
    #[rupa(crate = rupa_core)]
    Wrapped = "documents" {
        #[id]
        id: i64,
        body: Json<Vec<String>>,
        previous: Option<Json<Vec<String>>>,
    }
);

rupa_macros::table!(
    /// The same columns marked `#[column(json)]`.
    #[rupa(crate = rupa_core)]
    Marked = "documents" {
        #[id]
        id: i64,
        #[column(json)]
        body: Vec<String>,
        #[column(json)]
        previous: Option<Vec<String>>,
    }
);

fn literal() -> Table {
    Table::at(TableRef::new("documents"))
        .column(ColumnDef::new("id", ColumnType::BigInt))
        .column(ColumnDef::new("body", ColumnType::Json))
        .column(ColumnDef::new("previous", ColumnType::Json).nullable())
        .primary_key(["id"])
}

/// Every index kind and class a JSON column takes, over both columns of
/// `$table`.
macro_rules! indexes {
    ($table:ident) => {
        [
            BTree::on("documents_btree", $table::BODY)
                .and($table::PREVIOUS)
                .into(),
            Hash::on("documents_hash", $table::BODY).into(),
            Hash::on("documents_previous_hash", $table::PREVIOUS).into(),
            Gin::on("documents_gin", $table::BODY)
                .and($table::PREVIOUS)
                .into(),
            Gin::on_with("documents_path", JsonbPathOps, $table::BODY)
                .and_with(JsonbPathOps, $table::PREVIOUS)
                .into(),
        ]
    };
}

fn wrapped_indexes() -> [Index; 5] {
    indexes!(Wrapped)
}

fn marked_indexes() -> [Index; 5] {
    indexes!(Marked)
}

fn planned(table: Table, indexes: [Index; 5]) -> Plan {
    indexes
        .into_iter()
        .fold(Plan::new().create_table(table), Plan::create_index)
}

#[test]
fn either_form_is_the_literal_table() {
    assert_eq!(Table::of::<Wrapped>(), literal());
    assert_eq!(Table::of::<Marked>(), literal());
}

#[test]
fn either_form_takes_the_same_index_kinds_and_operator_classes() {
    let default = Index::new(
        "documents_gin",
        Wrapped::TABLE,
        ["body", "previous"].map(|name| IndexColumn::new(name, ColumnType::Json)),
    )
    .method(Gin::METHOD);
    let names_and_types =
        |index: &Index| -> Vec<_> { index.columns().map(|c| (c.name, c.ty)).collect() };

    assert_eq!(wrapped_indexes(), marked_indexes());
    assert_eq!(
        names_and_types(&wrapped_indexes()[3]),
        names_and_types(&default)
    );
}

#[test]
fn either_form_has_the_checksum_of_the_literal_table() {
    let create = plan_digest(|| Plan::new().create_table(literal()));

    assert_eq!(
        plan_digest(|| Plan::new().create_table(Table::of::<Wrapped>())),
        create
    );
    assert_eq!(
        plan_digest(|| Plan::new().create_table(Table::of::<Marked>())),
        create
    );
    assert_eq!(
        plan_digest(|| planned(Table::of::<Wrapped>(), wrapped_indexes())),
        plan_digest(|| planned(Table::of::<Marked>(), marked_indexes()))
    );
}

/// The checksum these tables had while a `Vec<String>` field was a JSON
/// column without being marked. Changing this value changes applied
/// checksums: it needs a new `CHECKSUM_FORMAT`, never an updated expectation.
#[test]
fn either_form_keeps_the_checksum_of_the_unmarked_field() {
    macro_rules! digest_of {
        ($table:ident) => {
            plan_digest(|| {
                Plan::new()
                    .create_table(Table::of::<$table>())
                    .create_index(Gin::on("documents_gin", $table::BODY).and($table::PREVIOUS))
                    .create_index(Gin::on_with("documents_path", JsonbPathOps, $table::BODY))
            })
            .to_string()
        };
    }

    let recorded = "ddf382d92a55100bf56212a0e15bff70c5b9212957bb1c00a91c9974b4ddcb1f";

    assert_eq!(digest_of!(Wrapped), recorded);
    assert_eq!(digest_of!(Marked), recorded);
}
