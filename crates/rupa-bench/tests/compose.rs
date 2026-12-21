//! `compose.yaml` repeats the image tags and ports the benchmarks default to.

use rupa_bench::servers::Server;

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
