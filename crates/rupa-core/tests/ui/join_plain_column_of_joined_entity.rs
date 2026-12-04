#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;
use rupa_core::{ColumnMeta, FromRow, ResultError, Row, Value};

struct Post {
    id: i64,
}

impl Post {
    const ID: Column<Post, i64, Scalar> = Column::scalar_in(TableRef::new("posts"), "id");
}

impl FromRow for Post {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Post { id: Self::ID.read(row, 0)? })
    }
}

impl Relation for Post {
    const TABLE: TableRef = TableRef::new("posts");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

impl Entity for Post {
    type Id = i64;
    type IdRef<'a> = &'a i64;

    fn id(&self) -> &i64 {
        &self.id
    }

    fn to_values(&self) -> Vec<Value> {
        vec![Self::ID.encode(&self.id)]
    }
}

fn main() {
    // A joined entity's columns go through its source handle.
    let _ = select::<User>().inner_join_on::<Post>(|(_, b)| Post::ID.eq(b.col(Post::ID)));
    let _ = select::<User>().inner_join_on::<Post>(|(a, _)| a.col(User::ID).eq(Post::ID));
    let _ = select::<User>().inner_join_on::<Post>(|_| Post::ID.eq(1));
}
