use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "audit")]
struct Audit { #[id] id: i64, message: String }
#[derive(Insertable)]
#[insertable(entity = Audit)]
struct NewAudit { id: i64, message: String }
fn main() {
    let a = Audit { id: 1, message: String::new() };
    let _ = select::<Audit>().all();
    let _ = get::<Audit>(&1);
    let _ = insert::<Audit>().values(&NewAudit { id: 1, message: String::new() });
    let _ = update::<Audit>().set(Audit::MESSAGE, &String::new());
    let _ = update::<Audit>().set_expr(Audit::ID, Audit::ID);
    let _ = delete::<Audit>().one(&a);
}
