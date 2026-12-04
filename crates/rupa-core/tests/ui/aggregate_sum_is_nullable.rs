#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    // A sum of integers is an Option<i64>, not a plain i64: NULL over no rows.
    let _: Query<Vec<i64>> = select::<User>().column(sum(User::ID));
}
