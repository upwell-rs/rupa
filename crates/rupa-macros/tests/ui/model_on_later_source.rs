use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, manager_id: Option<i64> }

#[derive(Debug, Entity)]
#[entity(table = "orders")]
pub struct Order { #[id] id: i64, user_id: i64, reviewer: Option<i64> }

#[derive(Debug, Entity)]
#[entity(table = "lines")]
pub struct Line { #[id] id: i64, #[column(references = Order)] order_id: i64 }

#[derive(Model)]
#[model(entity = User)]
pub struct Brief { id: i64, name: String }

#[derive(Model)]
#[model(entity = Order, inner_join = User on User::id == user_id && id == Line::order_id, left_join = Line)]
pub struct LaterTable { id: i64 }

#[derive(Model)]
#[model(entity = Order, inner_join = User as buyer on buyer::id == boss::id, left_join = User as boss on boss::id == reviewer)]
pub struct LaterAlias { id: i64 }

#[derive(Model)]
#[model(entity = User)]
pub struct LaterField {
    name: String,
    #[left_join(on = first::id == second::id)]
    first: Option<Brief>,
    #[left_join(on = second::id == manager_id)]
    second: Option<Brief>,
}

#[derive(Model)]
#[model(entity = User, inner_join = Order as placed on placed::id == early::id)]
pub struct GlobalBeforeField {
    name: String,
    #[left_join(on = early::id == manager_id)]
    early: Option<Brief>,
}

fn main() {}
