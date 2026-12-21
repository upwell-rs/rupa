use std::cell::{Cell, RefCell};
use std::fmt;

use rupa::ExecError;
use rupa::core::error::ResultError;

use super::*;
use crate::servers::COMPOSE_DATABASE;

const SERVERS: [Server; 2] = [Server::Postgres, Server::Mysql];

const PACE: Pace = Pace {
    attempts: 5,
    pause: Duration::from_millis(7),
};

#[derive(Debug)]
struct Denied;

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("password authentication failed")
    }
}

impl Error for Denied {}

impl From<ResultError> for Denied {
    fn from(_: ResultError) -> Self {
        Self
    }
}

impl ExecError for Denied {
    fn result_error(&self) -> Option<&ResultError> {
        None
    }

    fn kind(&self) -> ErrorKind {
        ErrorKind::Connection(ConnectionKind::Auth)
    }
}

fn transient() -> ConnectError {
    ConnectError::Connect(DatabaseError::other(io::Error::new(
        io::ErrorKind::ConnectionReset,
        "connection reset by peer",
    )))
}

fn unknown_mysql_database() -> ConnectError {
    ConnectError::Connect(DatabaseError::other(io::Error::other(
        "ERROR 1049 (42000): Unknown database 'rupa_bench'",
    )))
}

fn denied() -> ConnectError {
    ConnectError::Connect(DatabaseError::new(Denied))
}

#[test]
fn a_server_that_starts_late_is_waited_for() {
    for server in SERVERS {
        let attempts = Cell::new(0);
        let slept = RefCell::new(Vec::new());

        let outcome = server.wait_with(
            Origin::Compose,
            PACE,
            || {
                attempts.set(attempts.get() + 1);

                if attempts.get() < 3 {
                    return Err(transient());
                }

                Ok(())
            },
            |pause| slept.borrow_mut().push(pause),
        );

        assert!(outcome.is_ok(), "{server:?}: {outcome:?}");
        assert_eq!(attempts.get(), 3);
        assert_eq!(*slept.borrow(), vec![PACE.pause; 2]);
    }
}

#[test]
fn a_server_that_never_answers_gives_up_after_the_bound() {
    let attempts = Cell::new(0);

    let outcome = Server::Postgres.wait_with(
        Origin::Compose,
        PACE,
        || {
            attempts.set(attempts.get() + 1);

            Err(transient())
        },
        |_| {},
    );

    assert_eq!(attempts.get(), PACE.attempts);
    assert!(
        matches!(outcome, Err(ReadyError::TimedOut { attempts: 5, .. })),
        "{outcome:?}"
    );
}

#[test]
fn a_definite_refusal_stops_at_once_and_names_the_variable() {
    let refusals: [fn() -> ConnectError; 2] = [denied, unknown_mysql_database];

    for refusal in refusals {
        for server in SERVERS {
            let attempts = Cell::new(0);

            let outcome = server.wait_with(
                Origin::Configured,
                PACE,
                || {
                    attempts.set(attempts.get() + 1);

                    Err(refusal())
                },
                |_| panic!("slept after a definite refusal"),
            );
            let message = outcome.expect_err("refused").to_string();

            assert_eq!(attempts.get(), 1);
            assert!(message.contains(server.variable()), "{message}");
        }
    }
}

#[test]
fn the_default_url_refusal_says_to_recreate_the_servers() {
    let outcome = Server::Mysql.wait_with(
        Origin::Compose,
        PACE,
        || Err(unknown_mysql_database()),
        |_| {},
    );
    let message = outcome.expect_err("refused").to_string();

    assert!(message.contains("podman-compose down -v"), "{message}");
    assert!(message.contains("podman-compose up -d"), "{message}");
    assert!(message.contains(COMPOSE_DATABASE), "{message}");
    assert!(message.contains(Server::Mysql.variable()), "{message}");
}

#[test]
fn a_configuration_error_is_definite_and_an_io_error_is_not() {
    let invalid = ConnectError::invalid_url(io::Error::other("bad"));

    assert!(is_definite(&invalid));
    assert!(is_definite(&denied()));
    assert!(is_definite(&unknown_mysql_database()));
    assert!(!is_definite(&transient()));
}

#[test]
fn a_password_in_the_driver_text_is_redacted() {
    let outcome = Server::Postgres.wait_with(
        Origin::Compose,
        PACE,
        || {
            Err(ConnectError::Connect(DatabaseError::other(
                io::Error::other("cannot reach postgres://app:s3cret@127.0.0.1:1/db"),
            )))
        },
        |_| {},
    );
    let message = outcome.expect_err("gave up").to_string();

    assert!(!message.contains("s3cret"), "{message}");
    assert!(message.contains("127.0.0.1:1/db"), "{message}");
}

#[test]
fn the_mysql_error_number_is_read_from_the_text() {
    assert_eq!(
        mysql_code("ERROR 1049 (42000): Unknown database"),
        Some(1049)
    );
    assert_eq!(mysql_code("ERROR 1045 (28000): Access denied"), Some(1045));
    assert_eq!(
        mysql_code("MySqlError { ERROR 1049 (42000): Unknown database 'x' }"),
        Some(1049)
    );
    assert_eq!(mysql_code("connection refused"), None);
    assert_eq!(mysql_code("ERROR x (1): y"), None);
}
