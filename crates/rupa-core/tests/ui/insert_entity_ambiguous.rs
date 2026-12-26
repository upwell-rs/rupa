//! A shape of two entities does not say which one `insert()` writes to.

use rupa_core::column::{ColumnMeta, ScalarCodec, column_meta};
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;
use rupa_core::{CanInsert, ValueRef};

/// A table of ids.
struct Event;

impl Relation for Event {
    const TABLE: TableRef = TableRef::new("events");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] =
        &[column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key()];
}

impl CanInsert for Event {}

/// A table of ids.
struct Audit;

impl Relation for Audit {
    const TABLE: TableRef = TableRef::new("audits");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] =
        &[column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key()];
}

impl CanInsert for Audit {}

/// A row of either table.
struct Row;

impl Insertable<Event> for Row {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::I64(1)].into_iter()
    }
}

impl Insertable<Audit> for Row {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::I64(1)].into_iter()
    }
}

fn main() {
    let _ = insert::<Event>().values(&Row);
    let _ = insert().values(&Row);
    let _ = insert().values(&[Row, Row]);
}
