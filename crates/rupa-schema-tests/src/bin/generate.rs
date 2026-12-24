//! Generates the entities of a running server's database into `OUT_DIR`,
//! for the container tests: `generate <postgres|mysql> <url>`.

use std::error::Error;

use postgres::NoTls;
use rupa::drivers::mysql::MySqlExecutor;
use rupa::drivers::postgres_sync::PgExecutor;
use rupa::migrate::sync::read_schema;
use rupa_build::Migrations;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(engine), Some(url)) = (args.next(), args.next()) else {
        return Err("usage: generate <postgres|mysql> <url>".into());
    };
    let schema = match engine.as_str() {
        "postgres" => read_schema(&mut PgExecutor::new(postgres::Client::connect(
            &url, NoTls,
        )?))?,
        "mysql" => read_schema(&mut MySqlExecutor::connect(mysql::Opts::from_url(&url)?)?)?,
        other => return Err(format!("unknown engine `{other}`").into()),
    };

    Migrations::from_database("generated", schema).compile()?;

    Ok(())
}
