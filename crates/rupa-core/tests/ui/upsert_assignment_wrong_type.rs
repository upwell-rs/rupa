#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::excluded;
use rupa_core::prelude::*;

fn main() {
    let _ = insert::<User>()
        .values(&User::sample())
        .on_conflict(User::ID)
        .do_update_set(User::ACTIVE.to(excluded(User::EMAIL)));
}
