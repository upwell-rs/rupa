//! What is about one row is not there for an insert of several.

#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    let user = User::sample();
    let _ = insert().values(&[User::sample(), User::sample()]).returning_one();
    let _ = insert().values(&user).values(&user).returning_one();
    let _ = insert().values(&[User::sample()]).on_conflict(User::ID).do_nothing().outcome();
    let _ = insert().values(user);
}
