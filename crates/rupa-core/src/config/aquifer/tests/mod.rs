//! The config structs read through aquifer: values and defaults here,
//! the schema and the errors in their own modules.

use std::collections::HashMap;
use std::time::Duration;

use ::aquifer::schema::{ConfigShape, DescribedValue, FieldSchema, ValueSchema};
use ::aquifer::sources::{Env, Memory};
use ::aquifer::{Config, ConfigError, ConfigManager, MapResolver, Toml};

use crate::config::{
    DbConfig, DriverConfig, JournalMode, MySqlOptions, PoolConfig, PostgresOptions, SqliteOptions,
};

mod errors;
mod schema;

fn load<T: Config>(text: &str) -> Result<T, ConfigError> {
    let values = HashMap::from([
        (
            "DB_URL".to_owned(),
            "postgres://app:s3cret@db/app".to_owned(),
        ),
        ("DB_NAME".to_owned(), "replica".to_owned()),
        ("DB_POOL".to_owned(), "4".to_owned()),
    ]);

    ConfigManager::builder()
        .formats::<Toml>()
        .source(Memory::new(Toml, text))
        .resolver(Box::new(MapResolver(values)))
        .load()?
        .get_config("db")
}

fn loaded<T: Config>(text: &str) -> T {
    load(text).expect("the config is valid")
}

fn fields<T: Config>() -> &'static [FieldSchema] {
    let ConfigShape::Struct(fields) = T::SCHEMA.shape else {
        panic!("{} declares no struct", T::NAME);
    };

    fields
}

#[test]
fn an_empty_table_gives_the_default_of_each_type() {
    assert_eq!(loaded::<DbConfig>("[db]"), DbConfig::default());
    assert_eq!(loaded::<PoolConfig>("[db]"), PoolConfig::default());
    assert_eq!(
        loaded::<PostgresOptions>("[db]"),
        PostgresOptions::default()
    );
    assert_eq!(loaded::<SqliteOptions>("[db]"), SqliteOptions::default());
    assert_eq!(loaded::<MySqlOptions>("[db]"), MySqlOptions::default());
}

#[test]
fn a_field_missing_from_the_text_keeps_its_default() {
    let config: DbConfig = loaded(
        r#"
        [db]
        url = "sqlite::memory:"
        [db.pool]
        max_size = 3
        "#,
    );
    let options: DbConfig = loaded(
        r#"
        [db]
        url = "sqlite::memory:"
        journal_mode = "wal"
        "#,
    );

    assert_eq!(config, DbConfig::new("sqlite::memory:").max_connections(3));
    assert_eq!(
        options,
        DbConfig::new("sqlite::memory:")
            .driver(SqliteOptions::default().journal_mode(JournalMode::Wal))
    );
}

#[test]
fn placeholders_are_read_in_the_shared_fields() {
    let config: DbConfig = loaded(
        r#"
        [db]
        url = "${DB_URL}"
        qualifier = "${DB_NAME}"
        [db.pool]
        max_size = "${DB_POOL}"
        min_idle = "${UNSET:2}"
        acquire_timeout = "${UNSET:5s}"
        "#,
    );

    assert_eq!(
        config,
        DbConfig::new("postgres://app:s3cret@db/app")
            .qualifier("replica")
            .pool(
                PoolConfig::default()
                    .max_size(4)
                    .min_idle(Some(2))
                    .acquire_timeout(Some(Duration::from_secs(5)))
            )
    );
}

#[test]
fn driver_options_are_read_beside_the_shared_fields() {
    let config: DbConfig = loaded(
        r#"
        [db]
        url = "sqlite::memory:"
        driver = "sqlite"
        busy_timeout = "1s"
        foreign_keys = false
        "#,
    );
    let DriverConfig::Sqlite(options) = config.driver else {
        panic!("expected the SQLite driver, got {:?}", config.driver);
    };

    assert_eq!(
        options,
        SqliteOptions::default()
            .busy_timeout(Some(Duration::from_secs(1)))
            .foreign_keys(false)
    );
}

#[test]
fn environment_variables_set_text_and_pool_settings_only() {
    let read = |name: &str, value: &str| -> Result<DbConfig, ConfigError> {
        ConfigManager::builder()
            .source(Env::from_vars(
                "APP_",
                [("APP_DB__URL", "sqlite::memory:"), (name, value)],
            ))
            .load()?
            .get_config("db")
    };
    let config = DbConfig::new("sqlite::memory:");
    let second = Some(Duration::from_secs(1));

    for (name, value, expected) in [
        (
            "APP_DB__QUALIFIER",
            "replica",
            config.clone().qualifier("replica"),
        ),
        (
            "APP_DB__POOL__MAX_SIZE",
            "4",
            config.clone().max_connections(4),
        ),
        (
            "APP_DB__POOL__ACQUIRE_TIMEOUT",
            "1s",
            config
                .clone()
                .pool(PoolConfig::default().acquire_timeout(second)),
        ),
        (
            "APP_DB__BUSY_TIMEOUT",
            "1s",
            config
                .clone()
                .driver(SqliteOptions::default().busy_timeout(second)),
        ),
        (
            "APP_DB__JOURNAL_MODE",
            "wal",
            config
                .clone()
                .driver(SqliteOptions::default().journal_mode(JournalMode::Wal)),
        ),
    ] {
        assert_eq!(read(name, value).expect("the value is read"), expected);
    }

    for (name, value) in [
        ("APP_DB__FOREIGN_KEYS", "false"),
        ("APP_DB__STATEMENT_CACHE_SIZE", "64"),
    ] {
        read(name, value).expect_err("driver options are not converted from text");
    }

    load::<DbConfig>("[db]\nurl = \"sqlite::memory:\"\nstatement_cache_size = \"${DB_POOL}\"")
        .expect_err("nor are they from a placeholder");
}

#[test]
fn a_config_nests_in_an_applications_config() {
    /// An application's settings.
    #[derive(serde::Deserialize, ::aquifer::Config)]
    struct App {
        #[config(nested)]
        database: DbConfig,
    }

    let app: App = loaded(
        r#"
        [db.database]
        url = "${DB_URL}"
        "#,
    );
    let empty: App = loaded("[db]");
    let database = fields::<App>()[0].value;

    assert_eq!(app.database, DbConfig::new("postgres://app:s3cret@db/app"));
    assert_eq!(empty.database, DbConfig::default());
    assert!(matches!(database(), ValueSchema::Config { .. }));
    assert!(matches!(DbConfig::describe(), ValueSchema::Config { .. }));
}
