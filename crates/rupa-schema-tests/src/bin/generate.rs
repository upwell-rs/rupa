//! Generates the entities of a running server's database into `OUT_DIR`,
//! for the container tests: `generate <postgres|mysql> <url> [set]`.
//!
//! With the name of a set of `schema_change!` migrations, whose database it
//! is, the generator takes what their catalog says too. Otherwise the options are those of the tables and types the tests create: the
//! `tsvector` column left out, `sales.priority` the tests' own enum, and on
//! MySQL one enum shared by two `ENUM` columns of the same labels.

use std::error::Error;

use postgres::NoTls;
use rupa::drivers::mysql::MySqlExecutor;
use rupa::drivers::postgres_sync::PgExecutor;
use rupa::migrate::sync::read_schema;
use rupa::migrate::{Catalog, VersionScheme};
use rupa_build::{ColumnOptions, Engine, EnumOptions, Migrations, SchemaOptions, TableOptions};
use rupa_schema_tests_migrations::{Set, under};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(engine), Some(url)) = (args.next(), args.next()) else {
        return Err("usage: generate <postgres|mysql> <url> [set]".into());
    };
    let engine = match engine.as_str() {
        "postgres" => Engine::Postgres,
        "mysql" => Engine::MySql,
        other => return Err(format!("unknown engine `{other}`").into()),
    };
    let set = args
        .next()
        .map(|name| Set::named(&name).ok_or_else(|| format!("unknown set `{name}`")))
        .transpose()?;
    let (schema, options) = match engine {
        Engine::Postgres => (
            read_schema(&mut PgExecutor::new(postgres::Client::connect(
                &url, NoTls,
            )?))?,
            postgres_options(),
        ),
        Engine::MySql => (
            read_schema(&mut MySqlExecutor::connect(mysql::Opts::from_url(&url)?)?)?,
            mysql_options(),
        ),
        Engine::Sqlite => return Err("SQLite has no server to generate from".into()),
    };

    let generated = Migrations::from_database("generated", schema);

    match set {
        Some(set) => {
            let entries = under(engine.dialect(), set);
            let catalog = Catalog::new(set.name(), VersionScheme::Numbered, &entries)?;

            generated
                .schema(SchemaOptions::new(engine).derive("PartialEq"))
                .attributes_from(&catalog)
                .compile()?;
        }
        None => generated.schema(options).compile()?,
    }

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
