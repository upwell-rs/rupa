use super::*;
use crate::config::{DriverConfig, DurationError};

#[test]
fn a_url_without_a_scheme_is_reported_without_its_password() {
    let config = DbConfig::new("host=db user=app password = hunter2 dbname=app");

    let Err(error) = Registry::new().resolve(&config) else {
        panic!("a keyword string has no scheme");
    };
    let message = error.to_string();

    assert!(
        matches!(error, ConnectError::MissingScheme { .. }),
        "{message}"
    );
    assert!(!message.contains("hunter2"), "{message}");
    assert!(message.contains("password = ***"), "{message}");
}

#[test]
fn an_unknown_driver_is_reported_without_a_password() {
    let config = DbConfig::new("memory:").driver(DriverConfig::Other {
        name: "postgres://app:s3cret@db/app".into(),
        options: [].into(),
    });

    let Err(error) = Registry::new().resolve(&config) else {
        panic!("no driver is registered");
    };

    assert!(
        matches!(&error, ConnectError::UnknownDriver { name, .. } if name == "postgres://app:***@db/app"),
        "{error:?}"
    );
}

#[test]
fn a_refused_option_value_keeps_the_parsers_error() {
    let driver = DriverConfig::Other {
        name: "third-party".into(),
        options: [
            ("busy_timeout".to_owned(), "5 parsecs".to_owned()),
            ("strict".to_owned(), "maybe".to_owned()),
            ("verbose".to_owned(), " ON ".to_owned()),
        ]
        .into(),
    };
    let mut options = DriverOptions::new(&driver);

    let Err(timeout) = options.duration("busy_timeout") else {
        panic!("`5 parsecs` is no duration");
    };
    let Err(strict) = options.bool("strict") else {
        panic!("`maybe` is no boolean");
    };

    let ConnectError::InvalidOptionValue { key, source } = &timeout else {
        panic!("expected the duration parser's error, got {timeout:?}");
    };
    assert_eq!(key, "busy_timeout");
    assert!(matches!(
        source.downcast_ref::<DurationError>(),
        Some(DurationError::Unit { unit, .. }) if unit == "parsecs"
    ));
    assert!(
        matches!(&strict, ConnectError::InvalidOption { key, .. } if key == "strict"),
        "{strict:?}"
    );
    assert_eq!(options.bool("verbose").expect("a boolean"), Some(true));
    options.finish().expect("every option was taken");
}
