//! `.returning_model()` reads a model back, so the written shape has to be
//! one, and a model of one table is updated by a plain statement, which has
//! no `.returning_model()`.
use rupa::prelude::*;

/// A user.
#[derive(Entity)]
#[entity(table = "users", insert, update)]
pub struct User { #[id(generated)] id: i64, name: String }

/// An insert shape, which is not a model.
#[derive(Insertable)]
#[insertable(entity = User)]
pub struct NewUser { name: String }

/// A model that updates only its own row.
#[derive(Model)]
#[model(entity = User, update)]
pub struct Renamed { #[id] id: i64, name: String }

fn main() {
    let new = NewUser { name: String::new() };
    let _ = insert::<User>().values(&new).returning_model();

    let renamed = Renamed { id: 1, name: String::new() };
    let _ = update::<User>().values(&renamed).returning_model();
}
