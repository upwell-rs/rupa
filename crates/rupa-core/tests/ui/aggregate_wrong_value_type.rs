#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    // SUM adds integers or decimals; AVG averages numbers. Neither takes text.
    let _ = sum(User::EMAIL);
    let _ = avg(User::EMAIL);
    let _ = min(User::PREFS);
}
