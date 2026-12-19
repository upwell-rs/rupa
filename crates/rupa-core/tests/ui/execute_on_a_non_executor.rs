use rupa_core::prelude::*;

fn update() -> Query<u64> {
    raw().sql("UPDATE notes SET pinned = TRUE").affected()
}

fn main() {
    let _ = update().execute(&5i32);
}
