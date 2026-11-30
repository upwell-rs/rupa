#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::schema::{ClassSupport, Gin, Gist, IndexKind, JsonOpClass, OpClass, OperatorClass};

/// A GIN-only class over JSON documents.
struct Paths;

impl OpClass<Gin> for Paths {
    const CLASS: OperatorClass =
        OperatorClass::new("paths", Gin::METHOD).postgres(ClassSupport::Named("paths"));
}

impl JsonOpClass for Paths {}

fn main() {
    let _ = Gist::on_with("users_prefs", Paths, User::PREFS);
}
