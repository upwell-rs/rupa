//! Comparisons cannot be chained.

use rupa::prelude::*;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: Prefs }
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs { theme: String }

#[query(filter = id < $a < $b)]
fn f(a: i64, b: i64) -> Vec<User>;
fn main() {}
