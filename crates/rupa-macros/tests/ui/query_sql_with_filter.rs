//! A query takes SQL text or a filter, not both.

use rupa::prelude::*;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: Prefs }
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs { theme: String }

#[query(sql = "SELECT 1", filter = id == $id)]
fn f(id: i64) -> Vec<User>;
fn main() {}
