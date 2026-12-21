use rupa::prelude::*;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Prefs { theme: String }

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Limits { rows: u32 }

#[derive(Entity)]
#[entity(table = "users", update_columns)]
struct User {
    #[id] id: i64,
    wrapped: Json<Prefs>,
    #[column(json)] marked: Prefs,
    #[column(json)] limits: Limits,
}

fn main() {
    let prefs = || Prefs { theme: "dark".into() };
    let _ = update::<User>().set_expr(User::MARKED, User::LIMITS);
    let _ = update::<User>().set_expr(User::MARKED, Some(prefs()));
    let _ = update::<User>().set_expr(User::WRAPPED, prefs());
    let _ = update::<User>().set_expr(User::ID, User::MARKED);
}
