use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Brief<T> { id: i64, name: T }

fn main() {
    let _ = rupa::select::<Brief<i32>>();
}
