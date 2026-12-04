//! Composite primary keys, and a composite foreign key onto one.

use rupa::VarChar;
use rupa::migrate::Plan;
use rupa::migrate::schema::Table;

/// A shelf, keyed by its stack and its own key.
#[derive(Debug, Clone, PartialEq, rupa::Entity, rupa::Insertable)]
#[entity(table = "shelves", get, insert)]
pub struct Shelf {
    #[id]
    pub stack: VarChar<32>,
    #[id]
    pub key: VarChar<32>,
    pub label: String,
}

/// A slot on a shelf, which references the shelf by both parts of its key.
#[derive(Debug, Clone, PartialEq, rupa::Entity, rupa::Insertable)]
#[entity(
    table = "slots",
    foreign_key(fields = (shelf_stack, shelf_key), references = Shelf, relation = shelf),
    insert
)]
pub struct Slot {
    #[id]
    pub id: i64,
    pub shelf_stack: VarChar<32>,
    pub shelf_key: VarChar<32>,
}

/// Creates the shelves and their slots from the typed tables.
pub fn create_shelves() -> Plan {
    Plan::new()
        .create_table(Table::of::<Shelf>())
        .create_table(Table::of::<Slot>())
}
