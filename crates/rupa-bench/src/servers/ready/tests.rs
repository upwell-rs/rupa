//! Tests of waiting for a server: retries, the bounds, refusals and messages.

use std::cell::Cell;
use std::fmt;

use rupa::ExecError;
use rupa::core::error::ResultError;

use super::*;

const SERVERS: [Server; 2] = [Server::Postgres, Server::Mysql];

const PACE: Pace = Pace {
    total: Duration::from_secs(20),
    attempt: Duration::from_secs(5),
    pause: Duration::from_secs(1),
};

/// A login the server refused, as a driver reports it.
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

fn forbidden_mysql_database() -> ConnectError {
    ConnectError::Connect(DatabaseError::other(io::Error::other(
        "ERROR 1044 (42000): Access denied for user 'guest'@'%' to database 'rupa_bench'",
    )))
}

fn denied() -> ConnectError {
    ConnectError::Connect(DatabaseError::new(Denied))
}

/// What a wait came to, on a clock that only the attempts and sleeps move.
struct Waited {
    outcome: Result<(), ReadyError>,
    /// The time each attempt was given.
    limits: Vec<Duration>,
    /// The time the whole wait took.
    took: Duration,
}

/// Waits with [`PACE`]; attempt `n`, from 1, takes the time and gives the
/// result `attempt(n)` says, cut off at its limit.
fn wait(
    server: Server,
    origin: Origin,
    attempt: impl Fn(usize) -> (Duration, Result<(), ConnectError>),
) -> Waited {
    let clock = Cell::new(Duration::ZERO);
    let mut limits = Vec::new();

    let outcome = server.wait_with(
        origin,
        PACE,
        |limit| {
            limits.push(limit);

            let (took, result) = attempt(limits.len());

            clock.set(clock.get() + took.min(limit));

            if took > limit {
                return Err(Failure::Unanswered);
            }

            result.map_err(Failure::Connect)
        },
        |pause| clock.set(clock.get() + pause),
        || clock.get(),
    );

    Waited {
        outcome,
        limits,
        took: clock.get(),
    }
}

/// The message of a wait whose every attempt fails at once with `error`.
fn message(server: Server, origin: Origin, error: fn() -> ConnectError) -> String {
    wait(server, origin, |_| (Duration::ZERO, Err(error())))
        .outcome
        .expect_err("no server")
        .to_string()
}

#[test]
fn a_server_that_starts_late_is_waited_for() {
    for server in SERVERS {
        let waited = wait(server, Origin::Compose, |n| match n {
            1 => (Duration::ZERO, Err(transient())),
            2 => (Duration::MAX, Ok(())),
            _ => (Duration::ZERO, Ok(())),
        });

        assert!(waited.outcome.is_ok(), "{server:?}: {:?}", waited.outcome);
        assert_eq!(waited.limits.len(), 3);
        assert_eq!(waited.took, PACE.attempt + PACE.pause * 2);
    }
}

#[test]
fn quick_failures_give_up_at_the_deadline_with_the_last_error() {
    let waited = wait(Server::Postgres, Origin::Compose, |_| {
        (Duration::ZERO, Err(transient()))
    });

    assert!(waited.took <= PACE.total, "{:?}", waited.took);
    assert!(
        matches!(
            waited.outcome,
            Err(ReadyError::TimedOut {
                attempts: 20,
                source: Some(_),
                ..
            })
        ),
        "{:?}",
        waited.outcome
    );
}

#[test]
fn a_server_that_never_answers_gives_up_at_the_deadline_without_an_error() {
    let waited = wait(Server::Mysql, Origin::Compose, |_| (Duration::MAX, Ok(())));
    let error = waited.outcome.expect_err("gave up");

    assert_eq!(waited.took, PACE.total);
    assert_eq!(waited.limits, [5, 5, 5, 2].map(Duration::from_secs));
    assert!(error.source().is_none(), "{error:?}");
    assert_eq!(
        error.to_string(),
        "MySQL did not accept a connection after 4 attempts: it never answered"
    );
}

#[test]
fn a_silent_attempt_keeps_the_error_of_an_earlier_one() {
    let waited = wait(Server::Mysql, Origin::Compose, |n| match n {
        1 => (Duration::ZERO, Err(transient())),
        _ => (Duration::MAX, Ok(())),
    });
    let message = waited.outcome.expect_err("gave up").to_string();

    assert!(message.contains("connection reset by peer"), "{message}");
}

#[test]
fn an_attempt_that_cannot_start_ends_the_wait() {
    let outcome = Server::Mysql.wait_with(
        Origin::Compose,
        PACE,
        |_| Err(Failure::Start(io::Error::other("no threads left"))),
        |_| panic!("slept although no attempt can start"),
        || Duration::ZERO,
    );

    assert!(
        matches!(outcome, Err(ReadyError::Start { .. })),
        "{outcome:?}"
    );
}

#[test]
fn an_attempt_is_cut_off_at_its_limit() {
    let (release, blocked) = mpsc::channel::<()>();

    let silent = answer_within(Duration::from_millis(1), move || {
        blocked.recv().map_err(|_| Failure::Unanswered)
    });
    let answered = answer_within(Duration::MAX, || Err(Failure::Connect(transient())));

    drop(release);

    assert!(matches!(silent, Err(Failure::Unanswered)), "{silent:?}");
    assert!(matches!(answered, Err(Failure::Connect(_))), "{answered:?}");
}

#[test]
fn a_definite_refusal_stops_at_once_and_names_the_variable() {
    let refusals = [denied, unknown_mysql_database, forbidden_mysql_database];

    for refusal in refusals {
        for server in SERVERS {
            let waited = wait(server, Origin::Configured, |_| {
                (Duration::ZERO, Err(refusal()))
            });
            let message = waited.outcome.expect_err("refused").to_string();

            assert_eq!(waited.limits.len(), 1);
            assert_eq!(waited.took, Duration::ZERO);
            assert!(message.contains(server.variable()), "{message}");
        }
    }
}

#[test]
fn the_default_url_refusal_says_to_recreate_the_servers() {
    let message = message(Server::Mysql, Origin::Compose, unknown_mysql_database);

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
    let message = message(Server::Postgres, Origin::Compose, || {
        ConnectError::Connect(DatabaseError::other(io::Error::other(
            "cannot reach postgres://app:s3cret@127.0.0.1:1/db",
        )))
    });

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
