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
    // HAVING reads aggregates over the selected table, and never a window.
    let _ = select::<User>()
        .group_by(User::ACTIVE)
        .having(count(Post::ID).gt(1));
    let _ = select::<User>().having(count_all().over().gt(1));
}
