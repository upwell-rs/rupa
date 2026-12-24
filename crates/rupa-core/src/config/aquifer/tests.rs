use std::collections::HashMap;
use std::error::Error;
use std::time::Duration;

use ::aquifer::schema::{ConfigShape, DescribedValue, FieldSchema, ValueSchema};
use ::aquifer::sources::Memory;
use ::aquifer::{Config, ConfigError, ConfigManager, MapResolver, Toml};

use crate::config::{
    DbConfig, DriverConfig, MySqlOptions, PoolConfig, PostgresOptions, SqliteOptions,
};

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

fn defaults<T: Config>() -> Vec<(&'static str, &'static str)> {
    fields::<T>()
        .iter()
        .filter_map(|field| Some((field.name, field.default?)))
        .collect()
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
        DbConfig::new("sqlite::memory:").driver(SqliteOptions::default().journal_mode("wal"))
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
fn the_schema_states_the_defaults() {
    let names: Vec<&str> = fields::<DbConfig>()
        .iter()
        .map(|field| field.name)
        .collect();

    assert_eq!(names, ["url", "pool", "qualifier", "driver", "options"]);
    assert_eq!(
        defaults::<PoolConfig>(),
        [
            ("max_size", "10"),
            ("acquire_timeout", "30s"),
            ("idle_timeout", "10m"),
            ("max_lifetime", "30m"),
        ]
    );
    assert_eq!(
        defaults::<SqliteOptions>(),
        [("busy_timeout", "5s"), ("foreign_keys", "true")]
    );
    assert!(defaults::<PostgresOptions>().is_empty());
    assert!(defaults::<MySqlOptions>().is_empty());
    assert!(fields::<DbConfig>().iter().all(|field| !field.required));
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

#[test]
fn an_error_never_contains_the_urls_password() {
    for rest in [
        "[db.pool]\nmax_size = \"many\"",
        "[db.pool]\nacquire_timeout = \"5 parsecs\"",
        "[db.pool]\nunknown = 1",
        "qualifier = 1",
        "unknown = 1",
        "driver = \"sqlite\"\nforeign_keys = 1",
        "driver = \"memory\"\nsize = 1",
    ] {
        for url in ["postgres://app:s3cret@db/app", "${DB_URL}"] {
            let text = format!("[db]\nurl = \"{url}\"\n{rest}");

            let error = load::<DbConfig>(&text).expect_err("the config is refused");

            let mut source: Option<&dyn Error> = Some(&error);
            while let Some(current) = source {
                assert!(!format!("{current}").contains("s3cret"), "{current}");
                assert!(!format!("{current:?}").contains("s3cret"), "{current:?}");
                source = current.source();
            }
        }
    }
}
