#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::ColumnMeta;
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;

struct Post;

impl Post {
    const ID: Column<Post, i64, Scalar> = Column::scalar_in(TableRef::new("posts"), "id");
}

impl Relation for Post {
    const TABLE: TableRef = TableRef::new("posts");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

fn main() {
    // Two tables in one expression, outside any join.
    let _ = User::ID.eq(Post::ID);
    let _ = User::ACTIVE.eq(true).and(Post::ID.eq(1));
}
