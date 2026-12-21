//! The servers the `drivers` benchmark runs on: the ones already running, or
//! containers of its own.

use rupa_bench::servers::{Origin, Server, ServerError};
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};
use tokio::runtime::Runtime;

/// The server images the tests use, from the one file that decides them:
/// the benchmarks run the same versions, overridable the same way.
#[allow(dead_code, unused_imports)]
#[path = "../../../rupa-conformance/src/images/mod.rs"]
mod images;

/// Keeps the containers alive for the whole run.
#[derive(Default)]
pub struct Servers {
    _postgres: Option<ContainerAsync<Postgres>>,
    _mysql: Option<ContainerAsync<Mysql>>,
}

/// Starts a Postgres container; `None` when there is no container runtime.
pub async fn postgres_container(servers: &mut Servers) -> Option<String> {
    let node = Postgres::default()
        .with_tag(images::postgres())
        .start()
        .await;
    let node = node
        .map_err(|e| eprintln!("no Postgres container ({e}); skipping"))
        .ok()?;
    let url = format!(
        "postgres://postgres:postgres@127.0.0.1:{}/postgres",
        node.get_host_port_ipv4(5432)
            .await
            .expect("a published port")
    );

    servers._postgres = Some(node);

    Some(url)
}

/// Starts a MySQL container; `None` when there is no container runtime.
pub async fn mysql_container(servers: &mut Servers) -> Option<String> {
    let node = Mysql::default().with_tag(images::mysql()).start().await;
    let node = node
        .map_err(|e| eprintln!("no MySQL container ({e}); skipping"))
        .ok()?;
    let url = format!(
        "mysql://root@127.0.0.1:{}/test",
        node.get_host_port_ipv4(3306)
            .await
            .expect("a published port")
    );

    servers._mysql = Some(node);

    Some(url)
}

/// Waits for a container this run started.
fn started(server: Server, url: Option<String>) -> Result<Option<String>, ServerError> {
    let Some(url) = url else {
        return Ok(None);
    };

    server.wait_ready(Origin::Container, &url)?;

    Ok(Some(url))
}

/// The URLs of both servers. The servers that are already running are waited
/// for first, so a failure there starts no container; a container started
/// stays in `servers`, which the caller drops on every path.
pub fn setup(
    rt: &Runtime,
    servers: &mut Servers,
) -> Result<(Option<String>, Option<String>), ServerError> {
    let postgres = Server::Postgres.running()?;
    let mysql = Server::Mysql.running()?;
    let mut postgres_url = Server::Postgres.ready_url(postgres)?;
    let mut mysql_url = Server::Mysql.ready_url(mysql)?;

    if postgres_url.is_none() {
        let url = rt.block_on(postgres_container(servers));

        postgres_url = started(Server::Postgres, url)?;
    }

    if mysql_url.is_none() {
        let url = rt.block_on(mysql_container(servers));

        mysql_url = started(Server::Mysql, url)?;
    }

    Ok((postgres_url, mysql_url))
}
