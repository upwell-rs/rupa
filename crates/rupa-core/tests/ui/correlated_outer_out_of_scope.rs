#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::{Post, User};
use rupa_core::prelude::*;

fn main() {
    // A column of an enclosing statement outside a correlated subquery.
    let _ = select::<User>().filter(User::ID.eq(Post::USER_ID.outer()));

    // An aggregate cannot read only enclosing columns: one value per row of
    // the enclosing statement, not a group of the subquery.
    let _ = count(User::ID.outer());

    // A correlated condition must read an enclosing column.
    let _ = select::<Post>().correlate(Post::USER_ID.eq(1));
}
