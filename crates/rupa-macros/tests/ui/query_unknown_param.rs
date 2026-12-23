//! A filter cannot name a parameter that does not exist.

use rupa::prelude::*;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: Prefs }
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs { theme: String }

#[query(filter = email == $mail)]
fn f(email: &str) -> Vec<User>;
fn main() {}
