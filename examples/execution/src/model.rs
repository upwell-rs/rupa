//! The model every section uses: one entity, its schema, and the same
//! repository written once with plain `fn`s (sync) and once with `async fn`s.

use rupa::prelude::*;

/// A note: the only entity in the example.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "notes", insert)]
pub struct Note {
    #[id]
    pub id: i64,
    pub title: String,
}

/// The table, in SQL that SQLite and PostgreSQL both accept.
pub const SCHEMA: &str = "CREATE TABLE notes (id BIGINT PRIMARY KEY, title TEXT NOT NULL)";

/// A note with `id` and `title`.
pub fn note(id: i64, title: &str) -> Note {
    Note {
        id,
        title: title.into(),
    }
}

/// A sync repository: it runs on every connection whose `Mode` is
/// `Immediate` (a sync pool, connection or transaction).
#[repository]
pub trait Notes {
    #[query(insert)]
    fn add(&self, note: &Note) -> Result<u64, rupa::DatabaseError>;

    #[query(order_by = id)]
    fn all(&self) -> Result<Vec<Note>, rupa::DatabaseError>;
}

/// An async repository: it runs on every connection, sync or async, static
/// or erased, and can be shared as `Arc<dyn AsyncNotes>`.
#[repository]
pub trait AsyncNotes: Send + Sync {
    #[query(insert)]
    async fn add(&self, note: &Note) -> Result<u64, rupa::DatabaseError>;

    #[query(order_by = id)]
    async fn all(&self) -> Result<Vec<Note>, rupa::DatabaseError>;
}
