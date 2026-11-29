#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    let _ = get::<User>("7");
    let _ = delete::<User>().by_id(&7i32);
}
