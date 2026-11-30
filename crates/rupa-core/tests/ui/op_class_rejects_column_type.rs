#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::schema::{ClassSupport, Gin, IndexKind, IndexableWith, OpClass, OperatorClass};

/// A text-only GIN class.
struct Words;

impl OpClass<Gin> for Words {
    const CLASS: OperatorClass =
        OperatorClass::new("words", Gin::METHOD).postgres(ClassSupport::Named("words"));
}

impl IndexableWith<Words> for String {}

fn main() {
    let _ = Gin::on_with("users_id", Words, User::ID);
}
