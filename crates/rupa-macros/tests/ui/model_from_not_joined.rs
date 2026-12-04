use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Debug, Entity)]
#[entity(table = "orders")]
pub struct Order { #[id] id: i64, #[column(references = User)] user_id: i64 }

#[derive(Debug, Entity)]
#[entity(table = "coupons")]
pub struct Coupon { #[id] id: i64, code: String }

#[derive(Model)]
#[model(entity = User, inner_join = Order)]
pub struct NotJoined { name: String, #[from(Coupon::code)] code: String }

/// `User` is joined twice without an alias: a field can't say which one.
#[derive(Model)]
#[model(entity = Order, left_join = User via Order::user, inner_join = User via Order::user)]
pub struct Twice { id: i64, #[from(User::name)] name: String }

fn main() {}
