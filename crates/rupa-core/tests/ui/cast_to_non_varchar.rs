#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::ExprOps;

fn main() {
    let _ = User::EMAIL.cast::<i64>();
}
