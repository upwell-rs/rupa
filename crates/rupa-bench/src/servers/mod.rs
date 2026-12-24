//! Which database server a benchmark talks to.
//!
//! In order: the URL in `RUPA_BENCH_POSTGRES_URL` / `RUPA_BENCH_MYSQL_URL`; the
//! server `compose.yaml` starts, when something answers on its port; otherwise
//! [`Endpoint::Absent`], and the benchmark starts its own container or skips.
//! [`Server::wait_ready`] waits for a server that is still starting.

mod endpoint;
mod ready;

pub use endpoint::{COMPOSE_DATABASE, Endpoint, NotUnicode, Server, ServerError, exit_with};
pub use ready::{Origin, ReadyError};
