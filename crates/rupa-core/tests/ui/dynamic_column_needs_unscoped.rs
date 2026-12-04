#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::prelude::*;

fn main() {
    // A dynamic column is checked at run time, after an explicit `.unscoped()`.
    let id = Column::dynamic::<i64>(User::TABLE, "id");
    let _ = select::<User>().filter(id.eq(5));
    let _ = select::<User>().filter(id.eq(5).unscoped());
}
