use rupa::prelude::*;
/// Append-only: written by a trigger, never by the application, although
/// an insert shape for it exists.
#[derive(Entity)]
#[entity(table = "audit", get)]
struct Audit { #[id] id: i64, message: String }
#[derive(Insertable)]
#[insertable(entity = Audit)]
struct NewAudit { id: i64, message: String }
fn main() {
    let a = NewAudit { id: 1, message: String::new() };
    let _ = insert::<Audit>().values(&a);
}
