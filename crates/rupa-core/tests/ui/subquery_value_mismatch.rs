#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    // An IN subquery yields the tested expression's type, as a list does.
    let emails = select::<User>().column(User::EMAIL);
    let _ = User::ID.in_(emails);

    // A scalar subquery compares as its value type.
    let _ = User::ID.eq(scalar(select::<User>().column(User::EMAIL)));

    // EXISTS takes a select, not a value.
    let _ = exists(User::ID);
}
