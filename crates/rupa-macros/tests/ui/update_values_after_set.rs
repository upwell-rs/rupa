//! An update that has assignments or a filter takes no values: they would be
//! lost, or write more than the value's own row.
use rupa::prelude::*;

/// A user.
#[derive(Entity)]
#[entity(table = "users", update, update_columns)]
pub struct User { #[id] pub id: i64, pub name: String }

fn main() {
    let user = User { id: 1, name: String::new() };
    let _ = update::<User>().set(User::NAME, "x").values(&user);
    let _ = update::<User>().filter(User::ID.eq(1)).values(&[user]);
}
