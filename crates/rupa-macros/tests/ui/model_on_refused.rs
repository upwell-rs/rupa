use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, manager_id: Option<i64> }

#[derive(Model)]
#[model(entity = User)]
pub struct Brief { id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Named { name: String, #[left_join(on = boss::name == $name)] boss: Option<Brief> }

#[derive(Model)]
#[model(entity = User, inner_join = User as peer on count(peer::id) > 1)]
pub struct Counted { name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Both { name: String, #[inner_join(via = User::manager, on = boss::id == manager_id)] boss: Brief }

fn main() {}
