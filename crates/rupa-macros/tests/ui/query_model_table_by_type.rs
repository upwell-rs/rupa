use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, manager_id: Option<i64> }

#[derive(Debug, Entity)]
#[entity(table = "orders")]
pub struct Order { #[id] id: i64, #[column(references = User)] user_id: i64 }

#[derive(Debug, Entity)]
#[entity(table = "lines")]
pub struct Line { #[id] id: i64, order_id: i64 }

#[derive(Model)]
#[model(entity = Order, inner_join = User as buyer)]
pub struct Bought { id: i64 }

#[derive(Model)]
#[model(entity = Order, left_join = User via Order::user, inner_join = User via Order::user)]
pub struct Twice { id: i64 }

#[query(filter = Line::id == 1)]
fn not_joined() -> Vec<Bought>;

#[query(filter = User::name == "Ada")]
fn aliased() -> Vec<Bought>;

#[query(filter = Order::naem == "Ada")]
fn misspelled() -> Vec<Bought>;

#[query(filter = User::name == "Ada")]
fn ambiguous() -> Vec<Twice>;

#[query(filter = Order::id == 1)]
fn other_entity() -> Vec<User>;

fn main() {}
