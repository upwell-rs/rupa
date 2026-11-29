use super::*;

#[test]
fn a_url_without_a_scheme_is_reported_without_its_password() {
    let config = DbConfig::new("host=db user=app password = hunter2 dbname=app");

    let Err(error) = Registry::new().resolve(&config) else {
        panic!("a keyword string has no scheme");
    };
    let message = error.to_string();

    assert!(matches!(error, ConnectError::InvalidUrl(_)), "{message}");
    assert!(!message.contains("hunter2"), "{message}");
    assert!(message.contains("password = ***"), "{message}");
}
