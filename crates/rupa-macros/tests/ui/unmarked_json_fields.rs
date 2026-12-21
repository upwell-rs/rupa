use rupa::prelude::*;

#[derive(serde::Serialize, serde::Deserialize)]
struct Prefs { theme: String }

#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id] id: i64,
    prefs: Prefs,
    old_prefs: Option<Prefs>,
    tags: Vec<String>,
}

rupa::table!(Users = "users" { #[id] id: i64, prefs: Prefs });

fn main() {}
