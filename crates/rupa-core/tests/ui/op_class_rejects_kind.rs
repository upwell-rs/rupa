#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::schema::{Gist, IndexKind, JsonbPathOps};

fn main() {
    let _ = Gist::on_with("users_prefs", JsonbPathOps, User::PREFS);
}
