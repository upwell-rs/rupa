use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id]
    id: i64,
}

#[query(order_by = id)]
fn opened_rows() -> Result<impl Iterator<Item = User>, rupa::DatabaseError>;

#[query(order_by = id)]
fn opened_stream() -> Result<impl rupa::fetch::Stream<Item = User>, rupa::DatabaseError>;

fn main() {}
