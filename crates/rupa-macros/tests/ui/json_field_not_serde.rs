use rupa::prelude::*;

struct Opaque;

#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id] id: i64,
    #[column(json)] marked: Opaque,
    #[column(json)] nullable: Option<Opaque>,
    wrapped: rupa::Json<Opaque>,
}

fn main() {}
