//! Bounded and fixed-length bytes, keyed and indexed.

use rupa::migrate::Plan;
use rupa::migrate::schema::{BTree, ColumnDef, ColumnType, Index, IndexKind, Table};
use rupa::{VarBinary, VarChar};

/// A credential keyed by a fixed-length digest, with a unique bounded
/// secret and a bounded handle.
#[derive(Debug, Clone, PartialEq, rupa::Entity)]
#[entity(table = "credentials", insert)]
pub struct Credential {
    #[id]
    pub digest: [u8; 4],
    pub secret: VarBinary<8>,
    pub handle: VarChar<16>,
    pub salt: Option<VarBinary<8>>,
}

/// Creates the credentials, keyed by the digest, with unique indexes over
/// the secret and over the digest and handle together, all of which MySQL
/// refuses over unbounded `Vec<u8>` and `String` columns.
pub fn create_credentials() -> Plan {
    Plan::new()
        .create_table(Table::of::<Credential>())
        .create_index(Index::on("credentials_secret", Credential::SECRET).unique())
        .create_index(
            BTree::on("credentials_digest_handle", Credential::DIGEST)
                .and(Credential::HANDLE)
                .unique(),
        )
}

/// Adds a nullable two-byte tag to the credentials, so an added fixed-length
/// column keeps its length check.
pub fn add_credential_tag() -> Plan {
    Plan::new().add_column_to(
        <Credential as rupa::Relation>::TABLE,
        ColumnDef::new("tag", ColumnType::Binary(2)).nullable(),
    )
}

/// Renames the tag [`add_credential_tag`] adds to `label`: its length check
/// must follow it, which MySQL only allows by re-creating the check.
pub fn rename_credential_tag() -> Plan {
    Plan::new().rename_column(<Credential as rupa::Relation>::TABLE, "tag", "label")
}

/// Renames the tag onto `note`, a column the database holds but no
/// migration creates, so only the database refuses it: the rename fails and
/// leaves the tag and its length check as they were.
pub fn rename_credential_tag_onto_note() -> Plan {
    Plan::new().rename_column(<Credential as rupa::Relation>::TABLE, "tag", "note")
}

/// A stock table whose quantity a user-written check keeps positive.
pub fn create_stock() -> Plan {
    Plan::new().sql(
        "CREATE TABLE stock (id INTEGER PRIMARY KEY, qty INTEGER NOT NULL, CONSTRAINT stock_positive CHECK (qty > 0));",
    )
}

/// Renames the stock's checked quantity, which MySQL cannot do while the
/// user's check uses it: rupa rewrites only its own length checks.
pub fn rename_stock_qty() -> Plan {
    Plan::new().rename_column(rupa::core::ir::TableRef::new("stock"), "qty", "amount")
}
