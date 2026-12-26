//! What is about one row is not there for an insert of several.

use rupa_core::column::{ColumnMeta, ScalarCodec, column_meta};
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;
use rupa_core::{CanInsert, ValueRef};

/// A table of ids.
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

/// A row of the table.
struct Row;

impl Insertable<Event> for Row {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::I64(1)].into_iter()
    }
}

fn main() {
    let _ = insert().values(&[Row, Row]).returning_one();
    let _ = insert().values(&Row).values(&Row).returning_one();
    let _ = insert().values(&[Row]).on_conflict(Event::ID).do_nothing().outcome();
    let _ = insert().values(Row);
}
