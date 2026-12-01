//! Repositories whose execution mode is not enabled: each feature of this
//! crate must fail to compile with the macro's mode-gate error.

#[cfg(any(feature = "async-only", feature = "sync-only"))]
use rupa::prelude::*;

/// A row of the fixture table.
#[cfg(any(feature = "async-only", feature = "sync-only"))]
#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User {
    #[id]
    id: i64,
}

/// Plain `fn` methods need rupa's `sync`.
#[cfg(feature = "async-only")]
#[repository]
pub trait PlainFnUsers {
    #[query(filter = id == $id)]
    fn find(&self, id: i64) -> Result<Option<User>, DatabaseError>;
}

/// `async fn` methods need rupa's `async`.
#[cfg(feature = "sync-only")]
#[repository]
pub trait AsyncFnUsers: Send + Sync {
    #[query(filter = id == $id)]
    async fn find(&self, id: i64) -> Result<Option<User>, DatabaseError>;
}
