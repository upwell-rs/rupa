use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Named { name: String, #[count] users: i64 }

fn main() {
    let _ = select::<Named>().filter(|n| n.users.gt(1)).all();
}
