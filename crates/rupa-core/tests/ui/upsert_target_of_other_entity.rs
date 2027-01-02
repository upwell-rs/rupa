#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

struct Other;

fn main() {
    let foreign: Column<Other, String, Scalar> =
        Column::scalar_in(rupa_core::ir::TableRef::new("o"), "email");
    let _ = insert::<User>()
        .values(&User::sample())
        .on_conflict(foreign)
        .do_nothing();
}
