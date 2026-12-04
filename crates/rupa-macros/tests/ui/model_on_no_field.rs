use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, manager_id: Option<i64> }

#[derive(Model)]
#[model(entity = User)]
pub struct Brief { id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Boss { name: String, #[left_join(on = boss::idd == manager_id)] boss: Option<Brief> }

#[derive(Model)]
#[model(entity = User, inner_join = User as peer on peer::nme == name)]
pub struct Peer { #[from(peer::nam)] peer_name: String }

fn main() {}
