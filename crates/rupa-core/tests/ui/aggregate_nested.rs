#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    // Aggregates do not nest, and a window aggregate is no argument either.
    let _ = count(count(User::ID));
    let _ = max(count_all().over());
}
