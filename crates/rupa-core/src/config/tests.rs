//! The serialized form of the config types, their setters, and what their
//! errors leave out.

use std::time::Duration;

use serde_json::json;

use super::*;

fn parse(v: serde_json::Value) -> Result<DbConfig, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

#[test]
fn schemes() {
    assert_eq!(
        DbConfig::new("postgres://h/db").scheme().as_deref(),
        Some("postgres")
    );
    assert_eq!(
        DbConfig::new("sqlite::memory:").scheme().as_deref(),
        Some("sqlite")
    );
    assert_eq!(
        DbConfig::new("SQLite://x.db").scheme().as_deref(),
        Some("sqlite")
    );
    assert_eq!(DbConfig::new("memory:").scheme().as_deref(), Some("memory"));
    assert_eq!(DbConfig::new("no scheme").scheme(), None);
}

#[test]
fn passwords_are_redacted() {
    let c = DbConfig::new("postgres://app:s3cr@t@db:5432/app?sslmode=require");
    assert_eq!(
        c.redacted_url(),
        "postgres://app:***@db:5432/app?sslmode=require"
    );
    assert!(!format!("{c:?}").contains("s3cr"));
    for unchanged in [
        "postgres://app@db/x",
        "sqlite://data/a.db",
        "sqlite::memory:",
    ] {
        assert_eq!(redact_url(unchanged), unchanged);
    }
}

#[test]
fn debug_hides_passwords_every_driver_would_read() {
    for url in [
        "postgres://app:pa/ss@db/app",
        "postgres://app:pa?ss@db/app",
        "mysql://db/app?user=app&password=pa/ss",
        "host=db password = pa/ss dbname=app",
    ] {
        let config = DbConfig::new(url);

        assert!(!format!("{config:?}").contains("pa/ss"), "{url}");
        assert!(!config.redacted_url().contains("pa/ss"), "{url}");
    }
}

#[test]
fn durations() {
    for (text, ms) in [
        ("250ms", 250),
        ("30s", 30_000),
        ("1.5s", 1500),
        ("2m", 120_000),
        ("1h", 3_600_000),
        ("40", 40),
    ] {
        let d = Duration::from_millis(ms);
        assert_eq!(parse_duration(text), Ok(d), "{text}");
        assert_eq!(parse_duration(&format_duration(d)), Ok(d));
    }

    assert_eq!(parse_duration("5 parsecs"), Err(DurationError::Unit));
}

#[test]
fn refused_driver_options_carry_the_deserializers_error() {
    let options = |value: serde_json::Value| match value {
        serde_json::Value::Object(map) => map,
        other => panic!("options are an object, got {other}"),
    };

    let invalid = DriverConfig::from_parts("sqlite", options(json!({ "foreign_keys": "yes" })))
        .expect_err("`foreign_keys` is a boolean");
    let memory = DriverConfig::from_parts("memory", options(json!({ "size": 1 })))
        .expect_err("the memory driver takes no options");

    let DriverOptionsError::Invalid { driver, source } = &invalid else {
        panic!("expected the deserializer's error, got {invalid:?}");
    };
    assert_eq!(driver, "sqlite");
    assert!(source.is_data(), "{source}");
    assert!(matches!(memory, DriverOptionsError::MemoryOption { ref key } if key == "size"));
}

#[test]
fn a_refused_option_is_named_without_its_value() {
    let secret = "postgres://app:s3cret@db/app";
    let duration = "expected a duration such as \"500ms\", \"5s\", \"2m\", \"1h\" or \"off\", \
                    or a number of milliseconds";
    let modes = "expected one of `delete`, `truncate`, `persist`, `memory`, `wal`, `off`";

    for (driver, key, value, expected) in [
        ("sqlite", "busy_timeout", json!(secret), duration),
        (
            "sqlite",
            "busy_timeout",
            json!({ "secs": secret }),
            duration,
        ),
        (
            "sqlite",
            "foreign_keys",
            json!(secret),
            "expected a boolean",
        ),
        ("sqlite", "journal_mode", json!(secret), modes),
        ("sqlite", "journal_mode", json!(5), "expected a string"),
        (
            "sqlite",
            "statement_cache_size",
            json!(secret),
            "expected usize",
        ),
        (
            "sqlite",
            "statement_cache_size",
            json!(-1),
            "expected usize",
        ),
        ("postgres", "connect_timeout", json!(secret), duration),
        (
            "postgres",
            "application_name",
            json!([secret]),
            "expected a string",
        ),
        ("mysql", "init", json!(secret), "expected a sequence"),
        ("mysql", "init", json!([[secret]]), "expected a string"),
    ] {
        let options = [(key.to_owned(), value)].into_iter().collect();

        let error = DriverConfig::from_parts(driver, options).expect_err("the value is refused");

        assert_eq!(
            error.to_string(),
            format!("invalid options for driver `{driver}`: invalid `{key}`: {expected}")
        );
        assert!(!format!("{error:?}").contains("s3cret"), "{error:?}");
    }
}

#[test]
fn options_for_another_driver_are_refused_without_a_password() {
    let driver = DriverConfig::Other {
        name: "postgres://app:s3cret@db/app".into(),
        options: [].into(),
    };

    let error = driver.sqlite().expect_err("not a SQLite driver");

    assert!(!error.to_string().contains("s3cret"), "{error}");
}

#[test]
fn journal_modes_are_read_in_any_case_and_written_in_lowercase() {
    for (name, mode) in [
        ("delete", JournalMode::Delete),
        ("truncate", JournalMode::Truncate),
        ("persist", JournalMode::Persist),
        ("memory", JournalMode::Memory),
        ("wal", JournalMode::Wal),
        ("off", JournalMode::Off),
    ] {
        let options = SqliteOptions::default().journal_mode(mode);

        for text in [name.to_owned(), name.to_uppercase()] {
            let config = parse(json!({ "url": "sqlite::memory:", "journal_mode": text }))
                .expect("the mode is known");

            assert_eq!(config.driver, DriverConfig::Sqlite(options.clone()));
        }

        assert_eq!(json!(options)["journal_mode"], name);
    }
}

#[test]
fn an_unknown_journal_mode_is_refused_when_the_config_is_read() {
    let error = parse(json!({ "url": "sqlite::memory:", "journal_mode": "wall" }))
        .expect_err("a typo is no mode");

    assert!(error.contains("invalid `journal_mode`"), "{error}");
}

#[test]
fn refused_durations_carry_the_parsers_error() {
    let empty = parse_duration(" ").expect_err("no number");
    let huge = parse_duration("1e400").expect_err("not a plain number");
    let overflow = parse_duration("99999999999999999999999h").expect_err("too long");

    let DurationError::Number { source } = &empty else {
        panic!("expected a number error, got {empty:?}");
    };

    assert_eq!(Some(source), "".parse::<f64>().err().as_ref());
    assert_eq!(huge, DurationError::Unit);
    assert!(
        matches!(overflow, DurationError::Range { .. }),
        "{overflow:?}"
    );
    assert!(
        std::error::Error::source(&overflow)
            .is_some_and(|source| source.is::<std::time::TryFromFloatSecsError>()),
        "the source is the standard library's own error"
    );
}

#[test]
fn shared_fields_and_pool() {
    let c = parse(json!({
        "url": "sqlite::memory:",
        "qualifier": "primary",
        "pool": { "max_size": 4, "acquire_timeout": "5s", "idle_timeout": null, "max_lifetime": "off", "slow_statement": "200ms" },
    }))
    .unwrap();
    assert_eq!(c.qualifier.as_deref(), Some("primary"));
    assert_eq!(c.pool.max_size, 4);
    assert_eq!(c.pool.acquire_timeout, Some(Duration::from_secs(5)));
    assert_eq!(c.pool.idle_timeout, None);
    assert_eq!(c.pool.max_lifetime, None);
    assert_eq!(c.pool.slow_statement, Some(Duration::from_millis(200)));
    assert_eq!(c.driver, DriverConfig::Auto, "no tag, no options");
    assert!(parse(json!({ "url": "x:", "pool": { "max": 1 } })).is_err());
}

#[test]
fn tagged_driver_options_are_typed() {
    let c = parse(json!({
        "url": "sqlite://app.db",
        "driver": "sqlite",
        "busy_timeout": "1s",
        "journal_mode": "wal",
    }))
    .unwrap();
    assert_eq!(
        c.driver,
        DriverConfig::Sqlite(SqliteOptions {
            busy_timeout: Some(Duration::from_secs(1)),
            foreign_keys: true,
            journal_mode: Some(JournalMode::Wal),
            statement_cache_size: None,
        })
    );
    let err = parse(json!({ "url": "sqlite://a.db", "driver": "sqlite", "busy": "1s" }));
    assert!(
        err.unwrap_err().contains("busy"),
        "unknown options are refused"
    );
    let err = parse(json!({ "url": "memory:", "driver": "memory", "x": 1 }));
    assert!(err.is_err());
}

#[test]
fn untagged_options_infer_the_driver_from_the_scheme() {
    let c = parse(json!({ "url": "postgres://h/db", "application_name": "api" })).unwrap();
    assert_eq!(
        c.driver,
        DriverConfig::Postgres(PostgresOptions {
            application_name: Some("api".into()),
            connect_timeout: None,
            statement_cache_size: None,
        })
    );
    assert!(parse(json!({ "url": "foo://h", "x": 1 })).is_err());
}

#[test]
fn unknown_drivers_keep_their_options_as_strings() {
    let c = parse(json!({ "url": "duck://x", "driver": "duckdb", "threads": 4, "mode": "ro" }))
        .unwrap();
    let DriverConfig::Other { name, options } = &c.driver else {
        panic!("{c:?}")
    };
    assert_eq!(name, "duckdb");
    assert_eq!(options["threads"], "4");
    assert_eq!(options["mode"], "ro");
}

#[test]
fn round_trips() {
    for c in [
        DbConfig::new("sqlite::memory:"),
        DbConfig::new("mysql://h/db")
            .qualifier("replica")
            .driver(MySqlOptions {
                statement_cache_size: Some(64),
                init: vec!["SET time_zone = '+00:00'".into()],
            }),
        DbConfig::new("postgres://h/db").driver(DriverConfig::PostgresSync(PostgresOptions {
            application_name: None,
            connect_timeout: Some(Duration::from_secs(3)),
            statement_cache_size: Some(0),
        })),
        DbConfig::new("memory:").driver(DriverConfig::Memory),
    ] {
        let value = serde_json::to_value(&c).unwrap();
        assert_eq!(parse(value.clone()).unwrap(), c, "{value}");
    }
}

#[test]
fn setters_set_every_field() {
    let timeout = Some(Duration::from_secs(1));
    let pool = PoolConfig::default()
        .max_size(3)
        .min_idle(Some(1))
        .acquire_timeout(timeout)
        .idle_timeout(None)
        .max_lifetime(None)
        .slow_statement(timeout);
    let postgres = PostgresOptions::default()
        .application_name("api")
        .connect_timeout(timeout)
        .statement_cache_size(Some(0));
    let sqlite = SqliteOptions::default()
        .busy_timeout(None)
        .foreign_keys(false)
        .journal_mode(JournalMode::Wal)
        .statement_cache_size(Some(16));
    let mysql = MySqlOptions::default()
        .statement_cache_size(Some(8))
        .init(["SET a = 1".to_owned()]);
    let config = DbConfig::new("memory:")
        .url("sqlite::memory:")
        .pool(pool)
        .qualifier("replica")
        .driver(sqlite.clone());

    assert_eq!(
        pool,
        PoolConfig {
            max_size: 3,
            min_idle: Some(1),
            acquire_timeout: timeout,
            idle_timeout: None,
            max_lifetime: None,
            slow_statement: timeout,
        }
    );
    assert_eq!(
        postgres,
        PostgresOptions {
            application_name: Some("api".into()),
            connect_timeout: timeout,
            statement_cache_size: Some(0),
        }
    );
    assert_eq!(
        sqlite,
        SqliteOptions {
            busy_timeout: None,
            foreign_keys: false,
            journal_mode: Some(JournalMode::Wal),
            statement_cache_size: Some(16),
        }
    );
    assert_eq!(
        mysql,
        MySqlOptions {
            statement_cache_size: Some(8),
            init: vec!["SET a = 1".into()],
        }
    );
    assert_eq!(
        config,
        DbConfig {
            url: "sqlite::memory:".into(),
            pool,
            qualifier: Some("replica".into()),
            driver: DriverConfig::Sqlite(sqlite),
        }
    );
}
