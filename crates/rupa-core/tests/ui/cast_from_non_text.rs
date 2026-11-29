#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::{ExprOps, VarChar};

fn main() {
    let _ = User::ID.cast::<VarChar<8>>();
}
