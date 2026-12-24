//! A field that is no column type says that it is JSON.

use rupa::prelude::*;

/// A document.
#[derive(serde::Serialize, serde::Deserialize)]
struct Prefs { theme: String }

/// A table with fields of no column type.
#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id] id: i64,
    prefs: Prefs,
    old_prefs: Option<Prefs>,
    tags: Vec<String>,
}

rupa::table!(
    /// The same table without a row type.
    Users = "users" { #[id] id: i64, prefs: Prefs }
);

fn main() {}
