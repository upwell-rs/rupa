//! Which database server a benchmark talks to.
//!
//! In order: the URL in `RUPA_BENCH_POSTGRES_URL` / `RUPA_BENCH_MYSQL_URL`; the
//! server `compose.yaml` starts, when something answers on its port; otherwise
//! [`Endpoint::Absent`], and the benchmark starts its own container or skips.

use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// The URL the user set in the server's variable.
    Configured(String),
    /// The server `compose.yaml` starts, answering on its port.
    Compose(String),
    /// Neither: nothing was set and nothing answers.
    Absent,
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
            Self::Postgres => format!("postgres://postgres:postgres@127.0.0.1:{port}/postgres"),
            Self::Mysql => format!("mysql://root@127.0.0.1:{port}/test"),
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
    pub fn resolve_with(
        self,
        configured: Option<OsString>,
        reachable: impl FnOnce() -> bool,
    ) -> Result<Endpoint, NotUnicode> {
        if let Some(value) = configured {
            let url = value.into_string().map_err(|_| NotUnicode {
                variable: self.variable(),
            })?;

            return Ok(Endpoint::Configured(url));
        }

        if reachable() {
            return Ok(Endpoint::Compose(self.compose_url()));
        }

        Ok(Endpoint::Absent)
    }

    /// The URL to benchmark against, or `None` after saying on stderr how to
    /// start a server. Panics when the variable is not valid Unicode.
    pub fn url_or_skip(self, what: &str) -> Option<String> {
        let endpoint = self.resolve().unwrap_or_else(|e| panic!("{e}"));

        match endpoint {
            Endpoint::Configured(url) | Endpoint::Compose(url) => Some(url),
            Endpoint::Absent => {
                eprintln!("{}", self.skip_message(what));

                None
            }
        }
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

/// Whether something accepts connections on `port` of the loopback interface.
fn probe(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));

    TcpStream::connect_timeout(&address, PROBE).is_ok()
}

#[cfg(test)]
mod tests;
