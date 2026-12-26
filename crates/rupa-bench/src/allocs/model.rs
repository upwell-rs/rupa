//! The entities, write shapes and repositories the allocation cases run.
//! The lookups read a row with two `String`s, by id and by both strings.

use rupa::prelude::*;

/// A member: an id and two text columns.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "members", get, insert, update)]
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
    fn by_id(&self, id: i64) -> Result<Option<Member>, rupa::DatabaseError>;

    #[query(filter = email == $email && nick == $nick)]
    fn by_email_nick(&self, email: &str, nick: &str)
    -> Result<Option<Member>, rupa::DatabaseError>;
}

/// The lookups as an async repository, as an application injects it:
/// `Arc<dyn AsyncMembers>`, whose calls return a boxed `RepoFuture`.
#[repository]
pub trait AsyncMembers: Send + Sync {
    #[query(get)]
    async fn by_id(&self, id: i64) -> Result<Option<Member>, rupa::DatabaseError>;

    #[query(filter = email == $email && nick == $nick)]
    async fn by_email_nick(
        &self,
        email: &str,
        nick: &str,
    ) -> Result<Option<Member>, rupa::DatabaseError>;
}

/// The lookups as an async repository called on its concrete type: the
/// inherent methods of `StaticMembersRepo` return unboxed futures.
#[repository]
pub trait StaticMembers {
    #[query(get)]
    async fn by_id(&self, id: i64) -> Result<Option<Member>, rupa::DatabaseError>;
}

/// A member's handle, keyed by text: looked up by `&str`, so a caller holding
/// one allocates no `String`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "handles", get, insert)]
pub struct Handle {
    #[id]
    pub name: String,
    pub member: i64,
}

/// The handle lookup as a sync repository.
#[repository]
pub trait Handles {
    #[query(get)]
    fn by_name(&self, name: &str) -> Result<Option<Handle>, rupa::DatabaseError>;
}

/// SQLite schema for [`Handle`].
pub const HANDLES_SQLITE_DDL: &str = "
DROP TABLE IF EXISTS handles;
CREATE TABLE handles (
    name   TEXT PRIMARY KEY,
    member INTEGER NOT NULL
);";

/// Member `id`'s handle, as seeded.
pub fn handle_name(id: i64) -> String {
    format!("handle{id}")
}

/// One handle per member.
pub fn handles() -> Vec<Handle> {
    (1..=MEMBERS)
        .map(|member| Handle {
            name: handle_name(member),
            member,
        })
        .collect()
}

/// A member's place on a team, keyed by the team and the handle together: a
/// composite id, looked up by `(i64, &str)` without a `String`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "seats", get, insert)]
pub struct Seat {
    #[id]
    pub team: i64,
    #[id]
    pub handle: String,
    pub member: i64,
}

/// SQLite schema for [`Seat`].
pub const SEATS_SQLITE_DDL: &str = "
DROP TABLE IF EXISTS seats;
CREATE TABLE seats (
    team   INTEGER NOT NULL,
    handle TEXT NOT NULL,
    member INTEGER NOT NULL,
    PRIMARY KEY (team, handle)
);";

/// One seat per member, on team `member % 8`.
pub fn seats() -> Vec<Seat> {
    (1..=MEMBERS)
        .map(|member| Seat {
            team: member % 8,
            handle: handle_name(member),
            member,
        })
        .collect()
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

/// A member's note: appended with a generated id, so an insert never
/// conflicts and every call writes alike.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "notes", insert)]
pub struct Note {
    #[id(generated)]
    pub id: i64,
    pub member: i64,
    pub body: String,
}

/// A patch of a member's nick.
#[derive(Debug, Clone, PartialEq, Updatable)]
#[updatable(entity = Member)]
pub struct NickPatch {
    #[id]
    pub id: i64,
    pub nick: Option<String>,
}

/// SQLite schema for [`Note`].
pub const NOTES_SQLITE_DDL: &str = "
DROP TABLE IF EXISTS notes;
CREATE TABLE notes (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    member INTEGER NOT NULL,
    body   TEXT NOT NULL
);";

/// Writes of one value as a sync repository: an insert, a whole row
/// written back by id, and a patch.
#[repository]
pub trait Writes {
    #[query(insert)]
    fn add_note(&self, note: &Note) -> Result<u64, rupa::DatabaseError>;

    #[query(update)]
    fn save(&self, member: &Member) -> Result<bool, rupa::DatabaseError>;

    #[query(update)]
    fn patch(&self, patch: &NickPatch) -> Result<bool, rupa::DatabaseError>;
}

/// A new note as an `Insertable` struct.
#[derive(Debug, Clone, Insertable)]
#[insertable(entity = Note)]
pub struct NewNote {
    pub member: i64,
    pub body: String,
}

/// The same new note as a model.
#[derive(Debug, Clone, Model)]
#[model(entity = Note, insert)]
pub struct NoteModel {
    pub member: i64,
    pub body: String,
}

/// Every column of a member but its id, set by an `Updatable` struct.
#[derive(Debug, Clone, Updatable)]
#[updatable(entity = Member)]
pub struct MemberRow {
    #[id]
    pub id: i64,
    pub email: Option<String>,
    pub nick: Option<String>,
}

/// The same member as a model.
#[derive(Debug, Clone, Model)]
#[model(entity = Member, update)]
pub struct MemberModel {
    #[id]
    pub id: i64,
    pub email: String,
    pub nick: String,
}

/// The author of a post: the row a post joins.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "authors", insert)]
pub struct Author {
    #[id(generated)]
    pub id: i64,
    pub name: String,
}

/// A post by an author.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "posts", insert)]
pub struct Post {
    #[id(generated)]
    pub id: i64,
    pub title: String,
    #[column(references = Author)]
    pub author_id: i64,
}

/// A comment under a post: the rows a post loads.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "comments", insert)]
pub struct Comment {
    #[id(generated)]
    pub id: i64,
    #[column(references = Post)]
    pub post_id: i64,
    pub body: String,
}

/// An author as written with a post.
#[derive(Debug, Clone, Model)]
#[model(entity = Author, insert, update)]
pub struct AuthorModel {
    #[id]
    pub id: Option<i64>,
    pub name: String,
}

/// A comment as written under its post.
#[derive(Debug, Clone, Model)]
#[model(entity = Comment, insert(parent = post_id), update)]
pub struct CommentModel {
    #[id]
    pub id: Option<i64>,
    pub body: String,
}

/// A post written with its author and its comments.
#[derive(Debug, Clone, Model)]
#[model(entity = Post, insert, update)]
pub struct PostModel {
    #[id]
    pub id: Option<i64>,
    pub title: String,
    #[inner_join(insert, update)]
    pub author: AuthorModel,
    #[loaded(insert, update)]
    pub comments: Vec<CommentModel>,
}

/// SQLite schema for [`Author`], [`Post`] and [`Comment`].
pub const POSTS_SQLITE_DDL: &str = "
CREATE TABLE authors (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);
CREATE TABLE posts (
    id        INTEGER PRIMARY KEY,
    title     TEXT NOT NULL,
    author_id INTEGER NOT NULL REFERENCES authors (id)
);
CREATE TABLE comments (
    id      INTEGER PRIMARY KEY,
    post_id INTEGER NOT NULL REFERENCES posts (id),
    body    TEXT NOT NULL
);";
