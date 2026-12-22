//! A corpus of plans whose folded schema is compared with the database
//! after each one, and plans the catalog check refuses.

use rupa::core::ir::{ExprNode, TableRef};
use rupa::migrate::Plan;
use rupa::migrate::schema::{
    Check, ColumnDef, ColumnDefault, ColumnType, ConstraintKind, DdlExpr, ForeignKey, Index,
    IndexColumn, ReferentialAction, Table, Unique,
};
use rupa::{DialectId, Reference, Value};

use super::types::{change_address, change_parcel_state, create_parcels, rename_address};

const WRITERS: TableRef = TableRef::new("writers");

const DRAFTS: TableRef = TableRef::new("drafts");

const ENTRIES: TableRef = TableRef::new("entries");

/// The corpus on PostgreSQL, which also changes types.
const POSTGRES: &[fn() -> Plan] = &[
    create_writers,
    create_drafts,
    extend_drafts,
    rename_drafts,
    constrain_entries,
    unconstrain_entries,
    create_parcels,
    change_parcel_state,
    change_address,
    rename_address,
    drop_entries,
];

/// The corpus on MySQL, which has no types of its own.
const MYSQL: &[fn() -> Plan] = &[
    create_writers,
    create_drafts,
    extend_drafts,
    rename_drafts,
    constrain_entries,
    unconstrain_entries,
    drop_entries,
];

/// The corpus on SQLite, which neither adds nor drops a constraint.
const SQLITE: &[fn() -> Plan] = &[
    create_writers,
    create_drafts,
    extend_drafts,
    rename_drafts,
    unconstrain_entries,
    drop_entries,
];

/// The plans of the corpus on `dialect`, in order.
pub fn fold_corpus(dialect: DialectId) -> &'static [fn() -> Plan] {
    match dialect {
        DialectId::Postgres => POSTGRES,
        DialectId::MySql => MYSQL,
        _ => SQLITE,
    }
}

fn id() -> ColumnDef {
    ColumnDef::new("id", ColumnType::BigInt).identity()
}

fn column(name: &'static str, ty: ColumnType) -> IndexColumn {
    IndexColumn::new(name, ty)
}

/// Writers, with a unique name, a defaulted flag and a comment.
pub fn create_writers() -> Plan {
    Plan::new().create_table(
        Table::at(WRITERS)
            .comment("People who write")
            .column(id())
            .column(ColumnDef::new("name", ColumnType::VarChar(64)).unique())
            .column(
                ColumnDef::new("active", ColumnType::Bool)
                    .default(ColumnDefault::Value(Value::Bool(true))),
            )
            .primary_key(["id"]),
    )
}

/// Drafts by a writer, indexed by title.
fn create_drafts() -> Plan {
    Plan::new()
        .create_table(
            Table::at(DRAFTS)
                .column(id())
                .column(ColumnDef::new("title", ColumnType::VarChar(120)))
                .column(ColumnDef::new("writer_id", ColumnType::BigInt).nullable())
                .column(ColumnDef::new("body", ColumnType::Text).nullable())
                .primary_key(["id"])
                .foreign_key(
                    ForeignKey::new(
                        ["writer_id"],
                        Reference {
                            table: WRITERS,
                            columns: &["id"],
                        },
                    )
                    .on_delete(ReferentialAction::Cascade),
                ),
        )
        .create_index(Index::new(
            "drafts_title",
            DRAFTS,
            [column("title", ColumnType::VarChar(120))],
        ))
}

/// A rank, a renamed body, a unique index over rank and writer, and an
/// index leading with the writer, which serves its foreign key.
fn extend_drafts() -> Plan {
    Plan::new()
        .add_column_to(DRAFTS, ColumnDef::new("rank", ColumnType::Int).nullable())
        .rename_column(DRAFTS, "body", "content")
        .create_index(
            Index::new(
                "drafts_rank_writer",
                DRAFTS,
                [
                    column("rank", ColumnType::Int),
                    column("writer_id", ColumnType::BigInt),
                ],
            )
            .unique(),
        )
        .create_index(Index::new(
            "drafts_by_writer",
            DRAFTS,
            [
                column("writer_id", ColumnType::BigInt),
                column("title", ColumnType::VarChar(120)),
            ],
        ))
}

/// Drafts become entries, a column gets a comment and an index goes.
fn rename_drafts() -> Plan {
    Plan::new()
        .rename_table(DRAFTS, "entries")
        .comment_column(
            ENTRIES,
            ColumnDef::new("title", ColumnType::VarChar(120)).comment("Shown first"),
        )
        .drop_index(ENTRIES, "drafts_title")
}

/// A unique title and a check, which SQLite can't add to a table.
fn constrain_entries() -> Plan {
    Plan::new()
        .add_constraint(
            ENTRIES,
            Unique::new("entries_title", [column("title", ColumnType::VarChar(120))]),
        )
        .add_constraint(
            ENTRIES,
            Check::new(
                "entries_checked",
                DdlExpr::new(ExprNode::Value(Value::Bool(true))),
            ),
        )
        .drop_constraint(ENTRIES, "entries_checked", ConstraintKind::Check)
}

/// The rank goes, with the index over it.
fn unconstrain_entries() -> Plan {
    Plan::new()
        .drop_index(ENTRIES, "drafts_rank_writer")
        .drop_column(ENTRIES, "rank")
}

/// The entries go, and the writers stay.
fn drop_entries() -> Plan {
    Plan::new().drop_table(ENTRIES)
}

/// Drops the writers.
pub fn drop_writers() -> Plan {
    Plan::new().drop_table(WRITERS)
}

/// Adds a column to the writers.
pub fn add_writer_column() -> Plan {
    Plan::new().add_column_to(WRITERS, ColumnDef::new("bio", ColumnType::Text).nullable())
}

/// Adds a column to a table no migration creates.
pub fn add_legacy_column() -> Plan {
    Plan::new().add_column_to(
        TableRef::new("legacy"),
        ColumnDef::new("bio", ColumnType::Text).nullable(),
    )
}
