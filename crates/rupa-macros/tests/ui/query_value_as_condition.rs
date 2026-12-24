//! A value alone is not a condition.

use rupa::prelude::*;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: Prefs }
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs { theme: String }

#[query(filter = $flag)]
fn f(flag: bool) -> Vec<User>;
fn main() {}
