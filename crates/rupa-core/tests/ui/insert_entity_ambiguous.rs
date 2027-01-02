//! A shape of two entities does not say which one `insert()` writes to.

#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::{Post, User};
use rupa_core::ValueRef;
use rupa_core::prelude::*;

/// A row of either table.
struct Row;

impl Insertable<User> for Row {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::I64(1)].into_iter()
    }
}

impl Insertable<Post> for Row {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::I64(1)].into_iter()
    }
}

fn main() {
    let _ = insert::<User>().values(&Row);
    let _ = insert().values(&Row);
    let _ = insert().values(&[Row, Row]);
}
