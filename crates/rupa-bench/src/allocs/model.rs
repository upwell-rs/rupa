//! The entity and repositories the allocation cases run: a row with two
//! `String`s, looked up by id and by both strings.

use rupa::prelude::*;

/// A member: an id and two text columns.
#[derive(Debug, Clone, PartialEq, Entity, Gettable, Insertable)]
#[entity(table = "members")]
pub struct Member {
    #[id]
    pub id: i64,
    pub email: String,
    pub nick: String,
}

/// The lookups as a sync repository.
#[repository]
pub trait Members {
    #[query(get)]
    fn by_id(&self, id: i64) -> Result<Option<Member>, rupa::DynError>;

    #[query(filter = email == $email && nick == $nick)]
    fn by_email_nick(&self, email: &str, nick: &str) -> Result<Option<Member>, rupa::DynError>;
}

/// The lookups as an async, dyn-compatible repository (boxed futures), as an
/// application injects it: `Arc<dyn AsyncMembers>`.
#[repository]
pub trait AsyncMembers: Send + Sync {
    #[query(get)]
    async fn by_id(&self, id: i64) -> Result<Option<Member>, rupa::DynError>;

    #[query(filter = email == $email && nick == $nick)]
    async fn by_email_nick(
        &self,
        email: &str,
        nick: &str,
    ) -> Result<Option<Member>, rupa::DynError>;
}

/// The lookups as an async repository with unboxed `impl Future` methods.
#[repository(static_dispatch)]
pub trait StaticMembers {
    #[query(get)]
    async fn by_id(&self, id: i64) -> Result<Option<Member>, rupa::DynError>;
}

/// SQLite schema for [`Member`].
pub const MEMBERS_SQLITE_DDL: &str = "
DROP TABLE IF EXISTS members;
CREATE TABLE members (
    id    INTEGER PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    nick  TEXT NOT NULL
);";

/// Postgres schema for [`Member`].
pub const MEMBERS_POSTGRES_DDL: &str = "
DROP TABLE IF EXISTS members;
CREATE TABLE members (
    id    bigint PRIMARY KEY,
    email text NOT NULL UNIQUE,
    nick  text NOT NULL
);";

/// Members in the seeded tables.
pub const MEMBERS: i64 = 100;

/// Member `id`'s email and nick, as seeded.
pub fn member_fields(id: i64) -> (String, String) {
    (format!("member{id}@example.com"), format!("nick{id}"))
}

/// Members `1..=MEMBERS`.
pub fn members() -> Vec<Member> {
    (1..=MEMBERS)
        .map(|id| {
            let (email, nick) = member_fields(id);

            Member { id, email, nick }
        })
        .collect()
}
