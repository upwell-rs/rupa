//! Which database server a benchmark talks to.
//!
//! In order: the URL in `RUPA_BENCH_POSTGRES_URL` / `RUPA_BENCH_MYSQL_URL`; the
//! server `compose.yaml` starts, when something answers on its port; otherwise
//! [`Endpoint::Absent`], and the benchmark starts its own container or skips.

use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process;
use std::time::Duration;

use rupa::core::config::redact_url;

mod ready;

pub use ready::{Origin, Pace, ReadyError, is_definite};

/// The database only `compose.yaml` creates, so a default URL never reaches
/// a database someone else uses.
pub const COMPOSE_DATABASE: &str = "rupa_bench";

/// How long a probe waits for the compose server's port to answer.
const PROBE: Duration = Duration::from_millis(300);

/// A database server the benchmarks can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Server {
    /// PostgreSQL.
    Postgres,
    /// MySQL.
    Mysql,
}

/// Where a [`Server`] was found.
#[derive(Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// The URL the user set in the server's variable.
    Configured(String),
    /// The server `compose.yaml` starts, answering on its port.
    Compose(String),
    /// Neither: nothing was set and nothing answers.
    Absent,
}

impl Endpoint {
    /// The URL, unless the server is absent.
    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Configured(url) | Self::Compose(url) => Some(url),
            Self::Absent => None,
        }
    }

    /// Where the URL came from, unless the server is absent.
    pub fn origin(&self) -> Option<Origin> {
        match self {
            Self::Configured(_) => Some(Origin::Configured),
            Self::Compose(_) => Some(Origin::Compose),
            Self::Absent => None,
        }
    }
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configured(url) => f.debug_tuple("Configured").field(&redact_url(url)).finish(),
            Self::Compose(url) => f.debug_tuple("Compose").field(&redact_url(url)).finish(),
            Self::Absent => f.write_str("Absent"),
        }
    }
}

/// The server's variable holds text that is not valid Unicode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotUnicode {
    /// The variable.
    pub variable: &'static str,
}

impl fmt::Display for NotUnicode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not valid Unicode", self.variable)
    }
}

impl Error for NotUnicode {}

impl Server {
    /// The variable that names a server of your own.
    pub const fn variable(self) -> &'static str {
        match self {
            Self::Postgres => "RUPA_BENCH_POSTGRES_URL",
            Self::Mysql => "RUPA_BENCH_MYSQL_URL",
        }
    }

    /// The port `compose.yaml` publishes, on the loopback interface.
    pub const fn compose_port(self) -> u16 {
        match self {
            Self::Postgres => 15432,
            Self::Mysql => 13306,
        }
    }

    /// The URL of the server `compose.yaml` starts.
    pub fn compose_url(self) -> String {
        let port = self.compose_port();

        match self {
            Self::Postgres => {
                format!("postgres://postgres:postgres@127.0.0.1:{port}/{COMPOSE_DATABASE}")
            }
            Self::Mysql => format!("mysql://root@127.0.0.1:{port}/{COMPOSE_DATABASE}"),
        }
    }

    /// The server's name, for messages.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Postgres => "Postgres",
            Self::Mysql => "MySQL",
        }
    }

    /// Finds the server from the process environment and a probe of the
    /// compose port.
    pub fn resolve(self) -> Result<Endpoint, NotUnicode> {
        self.resolve_with(std::env::var_os(self.variable()), || {
            probe(self.compose_port())
        })
    }

    /// [`resolve`](Self::resolve) with the variable's value and the
    /// reachability check passed in. `reachable` runs only when no URL is set.
    /// A value that is empty or only whitespace counts as not set.
    pub fn resolve_with(
        self,
        configured: Option<OsString>,
        reachable: impl FnOnce() -> bool,
    ) -> Result<Endpoint, NotUnicode> {
        if let Some(value) = configured {
            let url = value.into_string().map_err(|_| NotUnicode {
                variable: self.variable(),
            })?;

            if !url.trim().is_empty() {
                return Ok(Endpoint::Configured(url));
            }
        }

        if reachable() {
            return Ok(Endpoint::Compose(self.compose_url()));
        }

        Ok(Endpoint::Absent)
    }

    /// [`resolve`](Self::resolve), then says on stderr where the server was
    /// found. Says nothing for [`Endpoint::Absent`].
    pub fn running(self) -> Result<Endpoint, NotUnicode> {
        self.running_with(std::env::var_os(self.variable()), || {
            probe(self.compose_port())
        })
    }

    /// [`running`](Self::running) with the inputs of
    /// [`resolve_with`](Self::resolve_with).
    pub fn running_with(
        self,
        configured: Option<OsString>,
        reachable: impl FnOnce() -> bool,
    ) -> Result<Endpoint, NotUnicode> {
        let endpoint = self.resolve_with(configured, reachable)?;

        match &endpoint {
            Endpoint::Configured(_) => eprintln!("{}: using {}", self.name(), self.variable()),
            Endpoint::Compose(_) => eprintln!(
                "{}: using the compose server on port {}",
                self.name(),
                self.compose_port()
            ),
            Endpoint::Absent => {}
        }

        Ok(endpoint)
    }

    /// [`running`](Self::running), and for [`Endpoint::Absent`] says on stderr
    /// how to start a server and that `what` is skipped.
    pub fn url_or_skip(self, what: &str) -> Result<Endpoint, NotUnicode> {
        self.skip_unless(self.running()?, what)
    }

    /// [`url_or_skip`](Self::url_or_skip) with the inputs of
    /// [`resolve_with`](Self::resolve_with).
    pub fn url_or_skip_with(
        self,
        what: &str,
        configured: Option<OsString>,
        reachable: impl FnOnce() -> bool,
    ) -> Result<Endpoint, NotUnicode> {
        self.skip_unless(self.running_with(configured, reachable)?, what)
    }

    fn skip_unless(self, endpoint: Endpoint, what: &str) -> Result<Endpoint, NotUnicode> {
        if endpoint == Endpoint::Absent {
            eprintln!("{}", self.skip_message(what));
        }

        Ok(endpoint)
    }

    /// The URL of a server that accepts connections, or `None` after saying
    /// why `what` is skipped. Waits for a server that is still starting.
    pub fn ready_url_or_skip(self, what: &str) -> Result<Option<String>, ServerError> {
        let endpoint = self.url_or_skip(what)?;

        let (Some(origin), Some(url)) = (endpoint.origin(), endpoint.url()) else {
            return Ok(None);
        };

        self.wait_ready(origin, url)?;

        Ok(Some(url.to_owned()))
    }

    /// The note printed when no server answers and `what` is skipped.
    pub fn skip_message(self, what: &str) -> String {
        format!(
            "no {} server; skipping {what}. Start one with `podman-compose up -d` \
             (or `docker compose up -d`) in the repository root, or set {}",
            self.name(),
            self.variable()
        )
    }
}

/// Why a benchmark has no usable server.
#[derive(Debug)]
#[non_exhaustive]
pub enum ServerError {
    /// A variable is not valid Unicode.
    NotUnicode(NotUnicode),
    /// The server did not become ready.
    Ready(ReadyError),
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUnicode(e) => e.fmt(f),
            Self::Ready(e) => e.fmt(f),
        }
    }
}

impl Error for ServerError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::NotUnicode(e) => Some(e),
            Self::Ready(e) => Some(e),
        }
    }
}

impl From<NotUnicode> for ServerError {
    fn from(error: NotUnicode) -> Self {
        Self::NotUnicode(error)
    }
}

impl From<ReadyError> for ServerError {
    fn from(error: ReadyError) -> Self {
        Self::Ready(error)
    }
}

/// Prints `error` on stderr and ends the process with a failure code: a
/// configuration problem is not a bug, so no panic.
pub fn exit_with(error: &dyn Error) -> ! {
    eprintln!("error: {error}");

    process::exit(1)
}

/// Whether something accepts connections on `port` of the loopback interface.
fn probe(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));

    TcpStream::connect_timeout(&address, PROBE).is_ok()
}

#[cfg(test)]
mod tests;
