//! The query, write and DSL cases every driver must pass.

mod aggregate;
mod aggregate_structs;
mod arrays;
mod bounded;
mod bytes;
mod composite;
mod composite_columns;
mod correlated;
mod cursor_sources;
mod decimal;
mod dsl;
mod enum_domains;
mod enum_operators;
mod enums;
mod filters;
mod json;
mod keys;
mod kinds;
mod pages;
mod relation;
mod select;
mod sets;
mod sources;
mod statics;
mod subqueries;
mod upsert;
mod write;

use super::*;

pub use aggregate::*;
pub use aggregate_structs::*;
pub use arrays::*;
pub use bounded::*;
pub use bytes::*;
pub use composite::*;
pub use composite_columns::*;
pub use correlated::*;
pub use cursor_sources::*;
pub use decimal::*;
pub use dsl::*;
pub use enum_domains::*;
pub use enum_operators::*;
pub use enums::*;
pub use filters::*;
pub use json::*;
pub use keys::*;
pub use kinds::*;
pub use pages::*;
pub use relation::*;
pub use select::*;
pub use sets::*;
pub use sources::*;
pub use statics::*;
pub use subqueries::*;
pub use upsert::*;
pub use write::*;

pub(super) async fn seed<E: Executor>(e: &E) {
    let all = items();
    let n = insert::<Item>()
        .values(&all)
        .affected()
        .execute(e)
        .await
        .expect("seed");
    assert_eq!(n, all.len() as u64);
}

pub(super) async fn ids<E: Executor>(e: &E, cond: Expr<bool, Item>) -> Vec<i64> {
    let rows = select::<Item>()
        .filter(cond)
        .order_by(Item::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("select");
    rows.into_iter().map(|i| i.id).collect()
}

pub(super) fn new_note(title: &str) -> NewNote {
    NewNote {
        title: title.into(),
        pinned: false,
    }
}

/// Whether the dialect has `RETURNING`; without it, generated values are
/// read back with a query instead.
pub(super) fn returning<E: Executor>(e: &E) -> bool {
    e.dialect().supports(Capability::Returning)
}

/// Inserts notes and returns them as stored (with generated ids).
pub(super) async fn insert_notes<E: Executor>(e: &E, notes: &[NewNote]) -> Vec<Note> {
    if returning(e) {
        return insert::<Note>()
            .values(notes)
            .returning_all()
            .execute(e)
            .await
            .unwrap();
    }

    let n = insert::<Note>()
        .values(notes)
        .affected()
        .execute(e)
        .await
        .unwrap() as usize;
    let mut newest = (select::<Note>()
        .order_by(Note::ID.desc())
        .limit(n as u64)
        .all())
    .execute(e)
    .await
    .unwrap();
    newest.reverse();
    newest
}
