//! Tests of tables described by typed definitions.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType, ForeignKey, Index, IndexColumn, Table, Unique};
use rupa_core::{Reference, Relation, VarChar};

use super::plans::{assert_distinct_digests, plan_digest};
use super::*;

rupa_macros::table!(
    #[rupa(crate = rupa_core)]
    Authors = "main"."authors" {
        #[id]
        id: i64,
    }
);

rupa_macros::table!(
    #[rupa(crate = rupa_core)]
    Accounts = "main"."accounts" {
        #[id(generated)]
        id: i64,
        #[column(references = Authors)]
        author_id: Option<i64>,
        nick: Option<VarChar<64>>,
        email: String,
        #[column(json)]
        prefs: serde_json::Value,
    }
);

fn literal_accounts() -> Table {
    Table::at(TableRef::with_schema("main", "accounts"))
        .column(ColumnDef::new("id", ColumnType::BigInt).identity())
        .column(ColumnDef::new("author_id", ColumnType::BigInt).nullable())
        .column(ColumnDef::new("nick", ColumnType::VarChar(64)).nullable())
        .column(ColumnDef::new("email", ColumnType::Text))
        .column(ColumnDef::new("prefs", ColumnType::Json))
        .primary_key(["id"])
        .foreign_key(ForeignKey::new(
            ["author_id"],
            Reference {
                table: TableRef::with_schema("main", "authors"),
                columns: &["id"],
            },
        ))
}

#[test]
fn a_typed_table_is_the_literal_table_it_describes() {
    assert_eq!(Table::of::<Accounts>(), literal_accounts());
}

#[test]
fn a_typed_table_has_the_checksum_of_its_literal_definition() {
    let typed = plan_digest(|| Plan::new().create_table(Table::of::<Accounts>()));
    let literal = plan_digest(|| Plan::new().create_table(literal_accounts()));

    assert_eq!(typed, literal);
}

#[test]
fn typed_columns_and_constraints_keep_the_checksum_of_their_literals() {
    let typed = plan_digest(|| {
        Plan::new()
            .add_column(Accounts::NICK)
            .create_index(Index::on("accounts_email", Accounts::EMAIL).unique())
            .add_constraint(
                Accounts::TABLE,
                Unique::on("accounts_email_nick", Accounts::EMAIL).and(Accounts::NICK),
            )
    });
    let literal = plan_digest(|| {
        let table = TableRef::with_schema("main", "accounts");

        Plan::new()
            .add_column_to(
                table,
                ColumnDef::new("nick", ColumnType::VarChar(64)).nullable(),
            )
            .create_index(
                Index::new(
                    "accounts_email",
                    table,
                    [IndexColumn::new("email", ColumnType::Text)],
                )
                .unique(),
            )
            .add_constraint(
                table,
                Unique::new(
                    "accounts_email_nick",
                    [
                        IndexColumn::new("email", ColumnType::Text),
                        IndexColumn::new("nick", ColumnType::VarChar(64)),
                    ],
                ),
            )
    });

    assert_eq!(typed, literal);
}

#[test]
fn a_changed_typed_table_changes_the_checksum() {
    let variants: [fn() -> Plan; 2] = [
        || Plan::new().create_table(Table::of::<Accounts>()),
        || Plan::new().create_table(Table::of::<Accounts>().without("nick")),
    ];

    assert_distinct_digests(
        &variants,
        "dropping a typed column must change the checksum",
    );
}

rupa_macros::table!(
    /// Files whose bytes are `Vec<u8>`.
    #[rupa(crate = rupa_core)]
    OwnedFiles = "files" {
        #[id]
        digest: Vec<u8>,
        body: Vec<u8>,
        preview: Option<Vec<u8>>,
    }
);

rupa_macros::table!(
    /// The same table, its bytes `Bytes`.
    #[rupa(crate = rupa_core)]
    SharedFiles = "files" {
        #[id]
        digest: rupa_core::__deps::bytes::Bytes,
        body: rupa_core::__deps::bytes::Bytes,
        preview: Option<rupa_core::__deps::bytes::Bytes>,
    }
);

/// `Vec<u8>` and `Bytes` are one column type, so changing a field from one
/// to the other changes no migration.
#[test]
fn a_table_has_one_checksum_for_either_byte_type() {
    let literal = Table::at(TableRef::new("files"))
        .column(ColumnDef::new("digest", ColumnType::Bytes))
        .column(ColumnDef::new("body", ColumnType::Bytes))
        .column(ColumnDef::new("preview", ColumnType::Bytes).nullable())
        .primary_key(["digest"]);
    let owned = plan_digest(|| Plan::new().create_table(Table::of::<OwnedFiles>()));
    let shared = plan_digest(|| Plan::new().create_table(Table::of::<SharedFiles>()));

    assert_eq!(Table::of::<OwnedFiles>(), literal);
    assert_eq!(Table::of::<SharedFiles>(), literal);
    assert_eq!(owned, shared);
}
