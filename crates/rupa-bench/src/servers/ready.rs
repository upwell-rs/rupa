//! Waiting for a server to accept the first connection.
//!
//! A container runtime publishes the port before the server inside listens,
//! and MySQL restarts once while it initializes. [`Server::wait_ready`]
//! retries for a bounded time, but stops at once on an answer that cannot
//! change: an unknown database, or one the login may not use.

use std::error::Error;
use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rupa::DbConfig;
use rupa::core::config::redact_url;
use rupa::core::error::{ConnectError, ConnectionKind, DatabaseError, ErrorKind};
use rupa::drivers::mysql::MySqlPool;
use rupa::drivers::postgres::{PgError, PgPool};
use tokio::runtime::Builder;

use super::endpoint::{COMPOSE_DATABASE, Server};

/// SQLSTATEs that a retry cannot change: unknown database, bad password,
/// invalid authorization, no privilege to connect to the database.
const POSTGRES_DEFINITE: [&str; 4] = ["3D000", "28P01", "28000", "42501"];

/// MySQL error numbers that a retry cannot change: unknown database, access
/// denied to the server, access denied to the database.
const MYSQL_DEFINITE: [u16; 3] = [1049, 1045, 1044];

/// How long and how often to retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pace {
    /// The bound on the whole wait.
    total: Duration,
    /// The bound on one attempt.
    attempt: Duration,
    /// Sleep between two attempts.
    pause: Duration,
}

impl Pace {
    /// Sixty seconds, at most five of them on one attempt.
    const DEFAULT: Self = Self {
        total: Duration::from_secs(60),
        attempt: Duration::from_secs(5),
        pause: Duration::from_millis(500),
    };
}

/// Where a server's URL came from; it decides what the error advises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Origin {
    /// The variable of the server.
    Configured,
    /// The default URL of the server `compose.yaml` starts.
    Compose,
    /// A container the benchmark started itself.
    Container,
}

/// A server that did not become ready.
#[derive(Debug)]
#[non_exhaustive]
#[must_use]
pub enum ReadyError {
    /// The server answered with a refusal that waiting does not change.
    Refused {
        /// The server.
        server: Server,
        /// Where its URL came from.
        origin: Origin,
        /// The refusal.
        source: ConnectError,
    },
    /// No attempt succeeded within the bound.
    TimedOut {
        /// The server.
        server: Server,
        /// How many attempts were made.
        attempts: u32,
        /// The last error an attempt gave; `None` when none was answered.
        source: Option<ConnectError>,
    },
    /// The thread or the runtime of an attempt could not be started.
    Start {
        /// The server.
        server: Server,
        /// Why.
        source: io::Error,
    },
}

impl fmt::Display for ReadyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused {
                server,
                origin,
                source,
            } => write!(
                f,
                "{} refused the connection: {}{}",
                server.name(),
                describe(source),
                advice(*server, *origin)
            ),
            Self::TimedOut {
                server,
                attempts,
                source,
            } => write!(
                f,
                "{} did not accept a connection after {attempts} attempts: {}",
                server.name(),
                source
                    .as_ref()
                    .map_or_else(|| "it never answered".to_owned(), |e| describe(e))
            ),
            Self::Start { server, source } => write!(
                f,
                "cannot start an attempt to reach {}: {source}",
                server.name()
            ),
        }
    }
}

impl Error for ReadyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Refused { source, .. } => Some(source),
            Self::TimedOut { source, .. } => source.as_ref().map(|e| e as _),
            Self::Start { source, .. } => Some(source),
        }
    }
}

/// The error's text, with the deepest cause appended when the top text lacks
/// it (tokio-postgres says only "db error"), a password redacted.
fn describe(error: &dyn Error) -> String {
    let top = error.to_string();
    let mut cause = error.source();
    let mut deepest = None;

    while let Some(next) = cause {
        deepest = Some(next.to_string());
        cause = next.source();
    }

    match deepest {
        Some(cause) if !top.contains(&cause) => redact_url(&format!("{top}: {cause}")).into_owned(),
        _ => redact_url(&top).into_owned(),
    }
}

fn advice(server: Server, origin: Origin) -> String {
    match origin {
        Origin::Configured => format!(". Check {}", server.variable()),
        Origin::Compose => format!(
            ". The server on port {} is not the one compose.yaml starts (database `{}`), \
             or is an older one: run `podman-compose down -v` and `podman-compose up -d`, \
             or set {} to a server of your own",
            server.compose_port(),
            COMPOSE_DATABASE,
            server.variable()
        ),
        Origin::Container => String::new(),
    }
}

impl Server {
    /// Connects once to `url`, retrying for a bounded time while the server
    /// starts; returns at once on a refusal that cannot change. Blocks, so
    /// call it outside a runtime.
    pub fn wait_ready(self, origin: Origin, url: &str) -> Result<(), ReadyError> {
        let config = Arc::new(DbConfig::new(url).max_connections(1));
        let started = Instant::now();

        self.wait_with(
            origin,
            Pace::DEFAULT,
            |limit| {
                let config = Arc::clone(&config);

                answer_within(limit, move || connect_once(self, &config))
            },
            thread::sleep,
            || started.elapsed(),
        )
    }

    /// [`wait_ready`](Self::wait_ready) with its effects passed in: `attempt`
    /// connects once within the time it is given, and `elapsed` is the time
    /// since the wait began.
    fn wait_with(
        self,
        origin: Origin,
        pace: Pace,
        mut attempt: impl FnMut(Duration) -> Result<(), Failure>,
        mut sleep: impl FnMut(Duration),
        elapsed: impl Fn() -> Duration,
    ) -> Result<(), ReadyError> {
        let mut attempts = 0;
        let mut last = None;

        loop {
            attempts += 1;

            match attempt(pace.attempt.min(pace.total.saturating_sub(elapsed()))) {
                Ok(()) => return Ok(()),
                Err(Failure::Connect(source)) if is_definite(&source) => {
                    return Err(ReadyError::Refused {
                        server: self,
                        origin,
                        source,
                    });
                }
                Err(Failure::Connect(source)) => last = Some(source),
                Err(Failure::Unanswered) => {}
                Err(Failure::Start(source)) => {
                    return Err(ReadyError::Start {
                        server: self,
                        source,
                    });
                }
            }

            if elapsed() + pace.pause >= pace.total {
                return Err(ReadyError::TimedOut {
                    server: self,
                    attempts,
                    source: last,
                });
            }

            sleep(pace.pause);
        }
    }
}

/// Why one attempt gave no connection.
#[derive(Debug)]
enum Failure {
    /// The driver reported an error.
    Connect(ConnectError),
    /// Nothing came back in time.
    Unanswered,
    /// The attempt's thread or runtime could not be started.
    Start(io::Error),
}

/// Runs `attempt` on a thread of its own and waits at most `limit` for its
/// result: the MySQL driver has no connect timeout. An attempt that takes
/// longer keeps its thread, and its late result is dropped, which is why a
/// failed send is ignored. One that panics counts as unanswered.
fn answer_within(
    limit: Duration,
    attempt: impl FnOnce() -> Result<(), Failure> + Send + 'static,
) -> Result<(), Failure> {
    let (sender, receiver) = mpsc::channel();

    thread::Builder::new()
        .spawn(move || {
            let _ = sender.send(attempt());
        })
        .map_err(Failure::Start)?;

    receiver
        .recv_timeout(limit)
        .unwrap_or(Err(Failure::Unanswered))
}

fn connect_once(server: Server, config: &DbConfig) -> Result<(), Failure> {
    let connected = match server {
        Server::Postgres => Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(Failure::Start)?
            .block_on(PgPool::connect(config))
            .map(drop),
        Server::Mysql => MySqlPool::connect(config).map(drop),
    };

    connected.map_err(Failure::Connect)
}

/// Whether waiting longer cannot help: a configuration error, a refused
/// login, or a database that is unknown or not allowed. I/O errors and "starting up" are not.
fn is_definite(error: &ConnectError) -> bool {
    match error {
        ConnectError::Connect(error) => refused_for_good(error),
        _ => true,
    }
}

fn refused_for_good(error: &DatabaseError) -> bool {
    if error.kind() == ErrorKind::Connection(ConnectionKind::Auth) {
        return true;
    }

    if let Some(PgError::Db(db)) = error.downcast_ref::<PgError>() {
        return db
            .code()
            .is_some_and(|state| POSTGRES_DEFINITE.contains(&state.code()));
    }

    mysql_code(&error.to_string()).is_some_and(|code| MYSQL_DEFINITE.contains(&code))
}

/// The number in a MySQL server error's text, `ERROR 1049 (42000): ...`,
/// wherever the text puts it.
fn mysql_code(text: &str) -> Option<u16> {
    let (_, digits) = text.split_once("ERROR ")?;
    let (code, _) = digits.split_once(' ')?;

    code.parse().ok()
}

#[cfg(test)]
mod tests;
