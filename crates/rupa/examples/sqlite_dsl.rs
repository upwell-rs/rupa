//! Custom DSL function, JSON path and dialect-specific SQL rendering.
//!
//! Run: `cargo run -p rupa --example sqlite_dsl --features sqlite`

#[path = "support/sqlite.rs"]
mod sqlite;

use rupa::prelude::*;
use rupa::{Dialect, DialectId, DslError};
use serde::{Deserialize, Serialize};

/// A JSON document stored on a profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Settings {
    theme: String,
}

/// A profile with its settings in a JSON column.
#[derive(Debug, Clone, Entity)]
#[entity(table = "profiles", insert)]
struct Profile {
    #[id]
    id: i64,
    name: String,
    settings: Json<Settings>,
}

#[rupa::dsl::function]
fn same_name_ci(
    dialect: &dyn Dialect,
    left: Expr<String>,
    right: Expr<String>,
) -> Result<Expr<bool>, DslError> {
    match dialect.id() {
        DialectId::Sqlite | DialectId::Postgres | DialectId::MySql => Ok(Expr::raw_op(
            "=",
            Expr::<String>::call("lower", [left]),
            Expr::<String>::call("lower", [right]),
        )),
        other => Err(DslError::unsupported("same_name_ci", other)),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pool = sqlite::open(
        "CREATE TABLE profiles (id INTEGER PRIMARY KEY, name TEXT NOT NULL, settings TEXT NOT NULL)",
    )?;
    insert::<Profile>()
        .values(&Profile {
            id: 1,
            name: "Ada".into(),
            settings: Json(Settings {
                theme: "dark".into(),
            }),
        })
        .affected()
        .execute(&pool)?;

    let query = select::<Profile>()
        .filter(same_name_ci(Profile::NAME, "ADA"))
        .filter(Profile::SETTINGS.path("theme").text().eq("dark"))
        .all();
    let rendered = rupa::sql::render_query(&query, &rupa::Sqlite)?;
    assert_eq!(rendered.params.len(), 2);
    assert!(!rendered.sql.contains("'ADA'"));
    assert_eq!(query.execute(&pool)?[0].id, 1);

    println!("custom DSL, JSON path and bound parameters passed");
    Ok(())
}
