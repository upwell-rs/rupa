use rupa::prelude::*;
/// Without `update`, the entity is no update shape for itself.
#[derive(Entity)]
#[entity(table = "users", insert)]
struct User { #[id] id: i64, email: String }
fn main() {
    let user = User { id: 1, email: String::new() };
    let _ = update::<User>().values(&user);
}
