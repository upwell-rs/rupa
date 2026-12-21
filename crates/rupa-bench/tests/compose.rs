//! `compose.yaml` repeats the image tags and ports the benchmarks default to.

use rupa_bench::servers::{COMPOSE_DATABASE, Server};

/// The image tags the tests use, from the one file that decides them.
#[allow(dead_code, unused_imports)]
#[path = "../../rupa-conformance/src/images/mod.rs"]
mod images;

const COMPOSE: &str = include_str!("../../../compose.yaml");

#[test]
fn the_image_tags_are_the_ones_the_tests_default_to() {
    let expected = [
        format!(
            "docker.io/library/postgres:${{RUPA_TEST_POSTGRES:-{}}}",
            images::POSTGRES
        ),
        format!(
            "docker.io/library/mysql:${{RUPA_TEST_MYSQL:-{}}}",
            images::MYSQL
        ),
    ];

    for image in expected {
        assert!(COMPOSE.contains(&image), "compose.yaml lacks `{image}`");
    }
}

#[test]
fn the_published_ports_are_the_ones_the_benchmarks_default_to() {
    let ports = [(Server::Postgres, 5432), (Server::Mysql, 3306)];

    for (server, inside) in ports {
        let mapping = format!("127.0.0.1:{}:{inside}", server.compose_port());

        assert!(COMPOSE.contains(&mapping), "compose.yaml lacks `{mapping}`");
    }
}

#[test]
fn only_compose_creates_the_database_the_default_urls_use() {
    let database = COMPOSE_DATABASE;
    let expected = [
        format!("POSTGRES_DB: {database}"),
        format!("MYSQL_DATABASE: {database}"),
        format!("\"-d\", \"{database}\""),
        format!("--database={database}"),
    ];

    for line in expected {
        assert!(COMPOSE.contains(&line), "compose.yaml lacks `{line}`");
    }

    for server in [Server::Postgres, Server::Mysql] {
        let url = server.compose_url();

        assert!(url.ends_with(&format!("/{database}")), "{url}");
    }
}

#[test]
fn the_postgres_data_stays_on_the_tmpfs_for_every_major() {
    assert!(COMPOSE.contains("PGDATA: /var/lib/postgresql/bench"));
    assert!(COMPOSE.contains("- /var/lib/postgresql\n"));
    assert!(!COMPOSE.contains("- /var/lib/postgresql/data"));
}
