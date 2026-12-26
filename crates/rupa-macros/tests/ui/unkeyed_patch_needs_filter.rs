use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t", update)]
struct User { #[id] id: i64, email: String }
#[derive(Updatable)]
#[updatable(entity = User)]
struct Rename { email: Option<String> }
fn main() {
    let _ = update::<User>().values(&Rename { email: None });
}
