use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType, ForeignKey, Table};
use rupa_core::{Reference, VarChar};
use rupa_macros::Entity;

use super::plans::{assert_distinct_digests, plan_digest};
use super::*;

/// A table with a composite key, typed.
#[derive(Entity)]
#[rupa(crate = rupa_core)]
#[entity(table = "items")]
pub struct Item {
    #[id]
    stack: VarChar<64>,
    #[id]
    key: VarChar<255>,
    value: String,
}

/// A table with a composite key of its own and a foreign key onto `Item`'s.
#[derive(Entity)]
#[rupa(crate = rupa_core)]
#[entity(
    table = "revisions",
    foreign_key(fields = (item_stack, item_key), references = Item, relation = item)
)]
pub struct Revision {
    #[id]
    item_stack: VarChar<64>,
    #[id]
    item_key: VarChar<255>,
    #[id]
    n: i32,
    body: String,
}

const ITEMS: TableRef = TableRef::new("items");

fn literal_items() -> Table {
    Table::at(ITEMS)
        .column(ColumnDef::new("stack", ColumnType::VarChar(64)))
        .column(ColumnDef::new("key", ColumnType::VarChar(255)))
        .column(ColumnDef::new("value", ColumnType::Text))
        .primary_key(["stack", "key"])
}

fn literal_revisions() -> Table {
    Table::named("revisions")
        .column(ColumnDef::new("item_stack", ColumnType::VarChar(64)))
        .column(ColumnDef::new("item_key", ColumnType::VarChar(255)))
        .column(ColumnDef::new("n", ColumnType::Int))
        .column(ColumnDef::new("body", ColumnType::Text))
        .primary_key(["item_stack", "item_key", "n"])
        .foreign_key(ForeignKey::new(
            ["item_stack", "item_key"],
            Reference {
                table: ITEMS,
                columns: &["stack", "key"],
            },
        ))
}

fn literal_plan() -> Plan {
    Plan::new()
        .create_table(literal_items())
        .create_table(literal_revisions())
}

#[test]
fn a_typed_composite_key_is_the_literal_table_it_describes() {
    assert_eq!(Table::of::<Item>(), literal_items());
    assert_eq!(Table::of::<Revision>(), literal_revisions());
    assert_eq!(
        plan_digest(|| {
            Plan::new()
                .create_table(Table::of::<Item>())
                .create_table(Table::of::<Revision>())
        }),
        plan_digest(literal_plan)
    );
}

/// Changing this value changes every applied schema checksum of a composite
/// key: it needs a new `CHECKSUM_FORMAT`, never an updated expectation.
#[test]
fn composite_key_encoding_is_stable() {
    assert_eq!(
        plan_digest(literal_plan).to_string(),
        "25538ae23b233be1feacedfad52071e4d031ab7c3420f23cac123f5b41e08e55"
    );
}

#[test]
fn the_parts_of_a_composite_key_and_their_order_are_checksummed() {
    let variants: [fn() -> Plan; 5] = [
        || Plan::new().create_table(literal_revisions()),
        || {
            Plan::new().create_table(Table {
                primary_key: vec!["item_key", "item_stack", "n"],
                ..literal_revisions()
            })
        },
        || {
            Plan::new().create_table(Table {
                primary_key: vec!["item_stack", "item_key"],
                ..literal_revisions()
            })
        },
        || {
            Plan::new().create_table(Table {
                foreign_keys: vec![ForeignKey::new(
                    ["item_key", "item_stack"],
                    Reference {
                        table: ITEMS,
                        columns: &["stack", "key"],
                    },
                )],
                ..literal_revisions()
            })
        },
        || {
            Plan::new().create_table(Table {
                foreign_keys: vec![ForeignKey::new(
                    ["item_stack", "item_key"],
                    Reference {
                        table: ITEMS,
                        columns: &["key", "stack"],
                    },
                )],
                ..literal_revisions()
            })
        },
    ];

    assert_distinct_digests(&variants, "every part of a key, in order, is its identity");
}
