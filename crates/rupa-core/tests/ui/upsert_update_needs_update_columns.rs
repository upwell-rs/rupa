use rupa_core::column::{ColumnMeta, ScalarCodec, column_meta};
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;
use rupa_core::{CanInsert, ValueRef};

/// Insertable, without the `update_columns` capability.
struct Event;

impl Event {
    const ID: Column<Event, i64, Scalar> = Column::scalar_in(<Event as Relation>::TABLE, "id");
}

impl Relation for Event {
    const TABLE: TableRef = TableRef::new("events");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] =
        &[column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key()];
}

impl CanInsert for Event {}

impl Insertable<Event> for Event {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::I64(1)].into_iter()
    }
}

fn main() {
    let _ = insert::<Event>()
        .values(&Event)
        .on_conflict(Event::ID)
        .do_update(Event::ID);
}
