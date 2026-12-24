//! Real servers' refusals end the wait at once: the driver's own errors for a
//! database that is unknown or that the login may not use. Each test stays in
//! its runtime's context, which a container needs to be removed, also when an
//! assertion fails.

use rupa::prelude::*;
use rupa_bench::servers::{Origin, ReadyError, Server};
use tokio::runtime::Runtime;

/// The containers of the `drivers` benchmark.
#[allow(dead_code)]
#[path = "../benches/drivers/servers.rs"]
mod servers;

use servers::{Servers, mysql_container, postgres_container};

/// Runs `setup` on the server at `url`, then expects the wait the benchmarks
/// use to be refused for good at each URL of `refused`, with the text beside it.
fn refuses(
    rt: &Runtime,
    server: Server,
    url: &str,
    setup: &[&'static str],
    refused: &[(String, &str)],
) {
    server
        .wait_ready(Origin::Container, url)
        .expect("the container accepts connections");
    rt.block_on(async {
        let db = rupa::connect(&DbConfig::new(url)).await.expect("connected");

        for statement in setup {
            raw()
                .sql(statement)
                .affected()
                .execute(&db)
                .await
                .expect("statement runs");
        }
    });

    for (url, text) in refused {
        let error = server
            .wait_ready(Origin::Configured, url)
            .expect_err("refused");

        assert!(matches!(error, ReadyError::Refused { .. }), "{error:?}");
        assert!(error.to_string().contains(text), "{error}");
    }
}

/// `url` with another database.
fn with_database(url: &str, database: &str) -> String {
    let (server, _) = url.rsplit_once('/').expect("a URL with a database");

    format!("{server}/{database}")
}

#[test]
fn postgres_refuses_an_unknown_and_a_forbidden_database() {
    let rt = Runtime::new().expect("tokio runtime");
    let _entered = rt.enter();
    let mut servers = Servers::default();
    let url = rt
        .block_on(postgres_container(&mut servers))
        .expect("a Postgres container");
    let setup = [
        "CREATE ROLE guest LOGIN PASSWORD 'guest'",
        "REVOKE CONNECT ON DATABASE postgres FROM PUBLIC",
    ];
    let refused = [
        (with_database(&url, "no_such_database"), "does not exist"),
        (
            url.replace("postgres:postgres@", "guest:guest@"),
            "permission denied for database",
        ),
    ];

    refuses(&rt, Server::Postgres, &url, &setup, &refused);
}

#[test]
fn mysql_refuses_an_unknown_and_a_forbidden_database() {
    let rt = Runtime::new().expect("tokio runtime");
    let _entered = rt.enter();
    let mut servers = Servers::default();
    let url = rt
        .block_on(mysql_container(&mut servers))
        .expect("a MySQL container");
    let setup = ["CREATE USER 'guest'@'%'"];
    let refused = [
        (with_database(&url, "no_such_database"), "ERROR 1049"),
        (url.replace("root@", "guest@"), "ERROR 1044"),
    ];

    refuses(&rt, Server::Mysql, &url, &setup, &refused);
}
