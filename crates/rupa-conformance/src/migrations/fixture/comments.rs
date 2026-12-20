//! Plans that create, change and remove comments of tables and columns.

use rupa::Value;
use rupa::core::ir::TableRef;
use rupa::migrate::Plan;
use rupa::migrate::schema::{ColumnDef, ColumnDefault, ColumnType, Table};

/// The table the comment plans share.
pub const VAULTS: TableRef = TableRef::new("vaults");

/// The table of what happened to a vault.
pub const VAULT_LOGS: TableRef = TableRef::new("vault_logs");

fn id() -> ColumnDef {
    ColumnDef::new("id", ColumnType::BigInt).identity()
}

/// The token column as it exists, a unique fixed-length one.
fn token() -> ColumnDef {
    ColumnDef::new("token", ColumnType::Binary(16)).unique()
}

/// The label column as it exists: bounded, required and defaulted.
fn label() -> ColumnDef {
    ColumnDef::new("label", ColumnType::VarChar(40))
        .default(ColumnDefault::Value(Value::Text("none".to_owned())))
}

/// Two tables created with a comment each, and commented columns, among them
/// a unique fixed-length one that MySQL also holds a length check for.
pub fn create_commented_vaults() -> Plan {
    Plan::new()
        .create_table(
            Table::at(VAULTS)
                .comment("Locked vaults, one per owner")
                .column(id())
                .column(token().comment("The vault's token"))
                .column(label().comment("Shown to the owner"))
                .primary_key(["id"]),
        )
        .create_table(
            Table::at(VAULT_LOGS)
                .comment("What happened to a vault")
                .column(id())
                .column(ColumnDef::new("event", ColumnType::Text).comment("The event's name"))
                .primary_key(["id"]),
        )
}

/// Adds a commented column, and changes the comment of a table and of the
/// unique fixed-length column, and removes the other table's.
pub fn comment_more_vaults() -> Plan {
    Plan::new()
        .add_column_to(
            VAULTS,
            ColumnDef::new("opened_at", ColumnType::Timestamp)
                .nullable()
                .comment("When it was last opened"),
        )
        .comment_table(VAULTS, Some("Vaults and their tokens"))
        .comment_column(VAULTS, token().comment("The token that opens it"))
        .comment_table(VAULT_LOGS, None)
}

/// Only comments: removes one of a column, changes another and a table's,
/// and removes the first table's.
pub fn change_and_remove_vault_comments() -> Plan {
    Plan::new()
        .comment_column(VAULTS, token())
        .comment_column(VAULTS, label().comment("Shown on the lid"))
        .comment_table(VAULTS, None)
        .comment_table(VAULT_LOGS, Some("Vault history"))
}

fn leaked(length: usize) -> &'static str {
    Box::leak("c".repeat(length).into_boxed_str())
}

/// A vaults table whose table comment is `length` characters long.
pub fn create_vaults_with_a_table_comment_of(length: usize) -> Plan {
    create_vaults_with_a_table_comment(leaked(length))
}

/// A vaults table whose table comment is `text`.
pub fn create_vaults_with_a_table_comment(text: &'static str) -> Plan {
    Plan::new().create_table(
        Table::at(VAULTS)
            .comment(text)
            .column(id())
            .primary_key(["id"]),
    )
}

/// A vaults table whose label comment is `length` characters long.
pub fn create_vaults_with_a_column_comment_of(length: usize) -> Plan {
    create_vaults_with_a_column_comment(leaked(length))
}

/// A vaults table whose label comment is `text`.
pub fn create_vaults_with_a_column_comment(text: &'static str) -> Plan {
    Plan::new().create_table(
        Table::at(VAULTS)
            .column(id())
            .column(label().comment(text))
            .primary_key(["id"]),
    )
}
