//! Waiting for a server to accept the first connection.
//!
//! A container runtime publishes the port before the server inside listens,
//! and MySQL restarts once while it initializes. [`Server::wait_ready`]
//! retries for a bounded time, but stops at once on an answer that cannot
//! change: an unknown database or a refused login.

use std::error::Error;
use std::fmt;
use std::io;
use std::thread;
use std::time::Duration;

use rupa::DbConfig;
use rupa::core::config::redact_url;
use rupa::core::error::{ConnectError, ConnectionKind, DatabaseError, ErrorKind};
use rupa::drivers::mysql::MySqlPool;
use rupa::drivers::postgres::{PgError, PgPool};
use tokio::runtime::Builder;

use super::Server;

/// SQLSTATEs that a retry cannot change: unknown database, bad password,
/// invalid authorization.
const POSTGRES_DEFINITE: [&str; 3] = ["3D000", "28P01", "28000"];

/// MySQL error numbers that a retry cannot change: unknown database, access
/// denied.
const MYSQL_DEFINITE: [u16; 2] = [1049, 1045];

/// How often and how long to retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Attempts before giving up.
    pub attempts: u32,
    /// Sleep between two attempts.
    pub pause: Duration,
}

impl Pace {
    /// Sixty seconds in half-second steps.
    pub const DEFAULT: Self = Self {
        attempts: 120,
        pause: Duration::from_millis(500),
    };
}

/// Where a server's URL came from; it decides what the error advises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        /// The last failure.
        source: ConnectError,
    },
    /// The runtime for the attempts could not be built.
    Runtime {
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
                describe(source)
            ),
            Self::Runtime { server, source } => write!(
                f,
                "cannot start a runtime to reach {}: {source}",
                server.name()
            ),
        }
    }
}

impl Error for ReadyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Refused { source, .. } | Self::TimedOut { source, .. } => Some(source),
            Self::Runtime { source, .. } => Some(source),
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
            super::COMPOSE_DATABASE,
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
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|source| ReadyError::Runtime {
                server: self,
                source,
            })?;
        let config = DbConfig::new(url).max_connections(1);

        self.wait_with(
            origin,
            Pace::DEFAULT,
            || runtime.block_on(connect_once(self, &config)),
            thread::sleep,
        )
    }

    /// [`wait_ready`](Self::wait_ready) with the attempt and the sleep passed
    /// in.
    pub fn wait_with(
        self,
        origin: Origin,
        pace: Pace,
        mut attempt: impl FnMut() -> Result<(), ConnectError>,
        mut sleep: impl FnMut(Duration),
    ) -> Result<(), ReadyError> {
        let mut attempts = 0;

        loop {
            attempts += 1;

            let source = match attempt() {
                Ok(()) => return Ok(()),
                Err(source) => source,
            };

            if is_definite(&source) {
                return Err(ReadyError::Refused {
                    server: self,
                    origin,
                    source,
                });
            }

            if attempts >= pace.attempts {
                return Err(ReadyError::TimedOut {
                    server: self,
                    attempts,
                    source,
                });
            }

            sleep(pace.pause);
        }
    }
}

async fn connect_once(server: Server, config: &DbConfig) -> Result<(), ConnectError> {
    match server {
        Server::Postgres => PgPool::connect(config).await.map(drop),
        Server::Mysql => MySqlPool::connect(config).map(drop),
    }
}

/// Whether waiting longer cannot help: a configuration error, a refused
/// login, or an unknown database. I/O errors and "starting up" are not.
pub fn is_definite(error: &ConnectError) -> bool {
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
