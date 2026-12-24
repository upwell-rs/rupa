//! The schema: each option as it is written, its default, and the secret URL.

use std::time::Duration;

use ::aquifer::Config;
use ::aquifer::schema::ValueSchema;

use super::{fields, loaded};
use crate::config::{DbConfig, MySqlOptions, PoolConfig, PostgresOptions, SqliteOptions};

fn defaults<T: Config>() -> Vec<(&'static str, &'static str)> {
    fields::<T>()
        .iter()
        .filter_map(|field| Some((field.name, field.default?)))
        .collect()
}

/// The shape of each field's value, by name.
fn shapes<T: Config>() -> Vec<(&'static str, String)> {
    fields::<T>()
        .iter()
        .map(|field| (field.name, format!("{:?}", (field.value)())))
        .collect()
}

/// The keys `value` is written with, sorted.
fn written(value: impl serde::Serialize) -> Vec<String> {
    let value = serde_json::to_value(value).expect("the options serialize");
    let mut keys: Vec<String> = value
        .as_object()
        .expect("the options are a table")
        .keys()
        .cloned()
        .collect();

    keys.sort_unstable();

    keys
}

/// The fields of `T`'s schema, sorted as [`written`] sorts them.
fn described<T: Config>() -> Vec<&'static str> {
    let mut names: Vec<&str> = fields::<T>().iter().map(|field| field.name).collect();

    names.sort_unstable();

    names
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
fn the_schema_describes_each_option_as_it_is_written() {
    let modes = r#"["delete", "truncate", "persist", "memory", "wal", "off"]"#;
    let duration = "Optional(String)".to_owned();
    let count = "Optional(Integer { signed: false })".to_owned();

    assert_eq!(
        shapes::<PoolConfig>(),
        [
            ("max_size", "Integer { signed: false }".to_owned()),
            ("min_idle", count.clone()),
            ("acquire_timeout", duration.clone()),
            ("idle_timeout", duration.clone()),
            ("max_lifetime", duration.clone()),
            ("slow_statement", duration.clone()),
        ]
    );
    assert_eq!(
        shapes::<PostgresOptions>(),
        [
            ("application_name", "Optional(String)".to_owned()),
            ("connect_timeout", duration.clone()),
            ("statement_cache_size", count.clone()),
        ]
    );
    assert_eq!(
        shapes::<SqliteOptions>(),
        [
            ("busy_timeout", duration),
            ("foreign_keys", "Bool".to_owned()),
            (
                "journal_mode",
                format!("Optional(Enum {{ name: \"JournalMode\", variants: {modes} }})")
            ),
            ("statement_cache_size", count),
        ]
    );
}

#[test]
fn the_schema_lists_every_option() {
    assert_eq!(described::<PoolConfig>(), written(PoolConfig::default()));
    assert_eq!(
        described::<PostgresOptions>(),
        written(PostgresOptions::default())
    );
    assert_eq!(
        described::<SqliteOptions>(),
        written(SqliteOptions::default())
    );
}

#[test]
fn a_duration_written_as_the_schema_says_is_accepted() {
    let second = Some(Duration::from_secs(1));

    let pool: PoolConfig = loaded(
        "[db]\nacquire_timeout = \"1s\"\nidle_timeout = \"1s\"\nmax_lifetime = \"off\"\nslow_statement = \"1s\"",
    );
    let postgres: PostgresOptions = loaded("[db]\nconnect_timeout = \"1s\"");
    let sqlite: SqliteOptions = loaded("[db]\nbusy_timeout = \"1s\"");

    assert_eq!(
        pool,
        PoolConfig::default()
            .acquire_timeout(second)
            .idle_timeout(second)
            .max_lifetime(None)
            .slow_statement(second)
    );
    assert_eq!(postgres, PostgresOptions::default().connect_timeout(second));
    assert_eq!(sqlite, SqliteOptions::default().busy_timeout(second));
}

#[test]
fn the_url_is_the_only_secret() {
    let secrets: Vec<&str> = fields::<DbConfig>()
        .iter()
        .filter(|field| field.secret)
        .map(|field| field.name)
        .collect();
    let url = &fields::<DbConfig>()[0];

    assert_eq!(secrets, ["url"]);
    assert!(matches!((url.value)(), ValueSchema::String));
}
