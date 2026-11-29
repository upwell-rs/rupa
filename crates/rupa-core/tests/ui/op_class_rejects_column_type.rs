#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::schema::{Gin, IndexKind, TrgmOps};

fn main() {
    let _ = Gin::on_with("users_id", TrgmOps, User::ID);
}
