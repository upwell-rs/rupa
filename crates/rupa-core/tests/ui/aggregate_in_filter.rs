#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    // An aggregate is one value per group, not per row: WHERE refuses it.
    let _ = select::<User>().filter(count(User::ID).gt(1));
}
