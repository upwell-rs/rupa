//! Errors name the refused option and never contain a config value.

use std::error::Error;

use super::load;
use crate::config::{DbConfig, SqliteOptions};

#[test]
fn a_refused_duration_names_its_option() {
    for (table, option) in [
        ("[db.pool]", "acquire_timeout"),
        ("[db.pool]", "idle_timeout"),
        ("[db.pool]", "max_lifetime"),
        ("[db]\ndriver = \"sqlite\"", "busy_timeout"),
        ("[db]\ndriver = \"postgres\"", "connect_timeout"),
    ] {
        let text = format!("{table}\n{option} = \"${{DB_URL}}\"");

        let error = load::<DbConfig>(&text)
            .expect_err("a URL is no duration")
            .to_string();

        assert!(
            error.contains(&format!("invalid `{option}`: expected a duration such as")),
            "{error}"
        );
    }
}

/// Asserts that no error in `error`'s chain contains the password.
fn assert_hides_the_password(error: &dyn Error) {
    let mut source = Some(error);

    while let Some(current) = source {
        assert!(!format!("{current}").contains("s3cret"), "{current}");
        assert!(!format!("{current:?}").contains("s3cret"), "{current:?}");
        source = current.source();
    }
}

#[test]
fn an_error_never_contains_the_urls_password() {
    let elsewhere = [
        "[db.pool]\nmax_size = \"many\"",
        "[db.pool]\nacquire_timeout = \"5 parsecs\"",
        "[db.pool]\nunknown = 1",
        "qualifier = 1",
        "unknown = 1",
        "driver = \"sqlite\"\nforeign_keys = 1",
        "driver = \"memory\"\nsize = 1",
    ];
    let misplaced = [
        "[db.pool]\nmax_size = \"{url}\"",
        "[db.pool]\nmin_idle = \"{url}\"",
        "[db.pool]\nacquire_timeout = \"{url}\"",
        "[db.pool]\nidle_timeout = \"{url}\"",
        "[db.pool]\nmax_lifetime = \"{url}\"",
        "driver = \"{url}\"\n[db.pool]\nmax_size = \"many\"",
        "driver = \"sqlite\"\nbusy_timeout = \"{url}\"",
        "driver = \"sqlite\"\nforeign_keys = \"{url}\"",
        "driver = \"sqlite\"\njournal_mode = \"{url}\"",
        "driver = \"sqlite\"\nstatement_cache_size = \"{url}\"",
        "driver = \"postgres\"\nconnect_timeout = \"{url}\"",
        "driver = \"postgres\"\nstatement_cache_size = \"{url}\"",
        "driver = \"mysql\"\ninit = \"{url}\"",
        "driver = \"memory\"\nsize = \"{url}\"",
        "connect_timeout = \"{url}\"",
    ];

    for rest in elsewhere.into_iter().chain(misplaced) {
        for url in ["postgres://app:s3cret@db/app", "${DB_URL}"] {
            let text = format!("[db]\nurl = \"{url}\"\n{rest}").replace("{url}", url);

            let error = load::<DbConfig>(&text).expect_err("the config is refused");

            assert_hides_the_password(&error);
        }
    }
}

#[test]
fn an_error_of_an_option_struct_never_contains_a_misplaced_url() {
    for option in [
        "busy_timeout",
        "foreign_keys",
        "journal_mode",
        "statement_cache_size",
    ] {
        for url in ["postgres://app:s3cret@db/app", "${DB_URL}"] {
            let error = load::<SqliteOptions>(&format!("[db]\n{option} = \"{url}\""))
                .expect_err("the option is refused");

            assert_hides_the_password(&error);
        }
    }
}
