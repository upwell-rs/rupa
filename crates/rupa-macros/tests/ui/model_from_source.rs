use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, manager_id: Option<i64> }

/// `User` is the base and a global join: a field must pin which it reads.
#[derive(Model)]
#[model(entity = User, left_join = User as boss on boss::id == manager_id)]
pub struct Unpinned { #[from(User::name)] name: String }

/// Source 1 is left-joined: its column may be `NULL`.
#[derive(Model)]
#[model(entity = User, left_join = User as boss on boss::id == manager_id)]
pub struct NotOption { #[from(User::name, source = 1)] boss_name: String }

/// There is no source 2.
#[derive(Model)]
#[model(entity = User, left_join = User as boss on boss::id == manager_id)]
pub struct NoSuchSource { #[from(User::name, source = 2)] name: Option<String> }

fn main() {}
