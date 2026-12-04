use rupa::prelude::*;
/// Append-only: written by a trigger, never by the application, although
/// the entity is an insert shape for itself.
#[derive(Entity, Insertable)]
#[entity(table = "audit", get)]
struct Audit { #[id] id: i64, message: String }
fn main() {
    let a = Audit { id: 1, message: String::new() };
    let _ = insert::<Audit>().value(&a);
}
