use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, #[column(references = User, relation = manager)] manager_id: Option<i64> }

#[derive(Model)]
#[model(entity = User)]
pub struct Brief { name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Managed { name: String, #[left_join(via = User::manager)] manager: Option<Brief> }

#[query(filter = manager::nmae == $name)]
fn misspelled_field(name: &str) -> Vec<Managed>;

#[query(filter = manger::name == $name)]
fn misspelled_join(name: &str) -> Vec<Managed>;

#[query(order_by = manager::name::first)]
fn too_deep() -> Vec<Managed>;

fn main() {}
