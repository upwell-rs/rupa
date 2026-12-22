//! Generates the entities of a running server's database into `OUT_DIR`,
//! for the container tests: `generate <postgres|mysql> <url>`.
//!
//! The options are those of the tables and types the tests create: the
//! `tsvector` column left out, `sales.priority` the tests' own enum, and on
//! MySQL one enum shared by two `ENUM` columns of the same labels.

use std::error::Error;

use postgres::NoTls;
use rupa::drivers::mysql::MySqlExecutor;
use rupa::drivers::postgres_sync::PgExecutor;
use rupa::migrate::sync::read_schema;
use rupa_build::{ColumnOptions, Engine, EnumOptions, Migrations, SchemaOptions, TableOptions};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(engine), Some(url)) = (args.next(), args.next()) else {
        return Err("usage: generate <postgres|mysql> <url>".into());
    };
    let (schema, options) = match engine.as_str() {
        "postgres" => (
            read_schema(&mut PgExecutor::new(postgres::Client::connect(
                &url, NoTls,
            )?))?,
            postgres_options(),
        ),
        "mysql" => (
            read_schema(&mut MySqlExecutor::connect(mysql::Opts::from_url(&url)?)?)?,
            mysql_options(),
        ),
        other => return Err(format!("unknown engine `{other}`").into()),
    };

    Migrations::from_database("generated", schema)
        .schema(options)
        .compile()?;

    Ok(())
}

/// The PostgreSQL options: `profiles.search` left out and `sales.priority`
/// the tests' `Priority`.
fn postgres_options() -> SchemaOptions {
    SchemaOptions::new(Engine::Postgres)
        .derive("PartialEq")
        .table(
            "profiles",
            TableOptions::new().column("search", ColumnOptions::new().skip()),
        )
        .enumeration(
            "crate::Priority",
            EnumOptions::new().existing().of("sales.priority"),
        )
}

/// The MySQL options: `orders.status` and `invoices.status`, of the same
/// labels in another order, share `Status`.
fn mysql_options() -> SchemaOptions {
    SchemaOptions::new(Engine::MySql)
        .derive("PartialEq")
        .enumeration(
            "Status",
            EnumOptions::new().of("orders.status").of("invoices.status"),
        )
}
