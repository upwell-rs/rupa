//! Tests of which server a benchmark uses.

use std::cell::Cell;

use super::*;

const SERVERS: [Server; 2] = [Server::Postgres, Server::Mysql];

#[test]
fn a_set_variable_wins_without_probing() {
    for server in SERVERS {
        let probed = Cell::new(false);

        let endpoint = server.resolve_with(Some("custom://host/db".into()), || {
            probed.set(true);
            true
        });

        assert_eq!(
            endpoint,
            Ok(Endpoint::Configured("custom://host/db".to_owned()))
        );
        assert!(!probed.get(), "{server:?} probed although a URL was set");
    }
}

#[test]
fn the_compose_server_is_used_when_it_answers() {
    for server in SERVERS {
        let endpoint = server.resolve_with(None, || true);

        assert_eq!(endpoint, Ok(Endpoint::Compose(server.compose_url())));
    }
}

#[test]
fn nothing_set_and_nothing_answering_is_absent() {
    for server in SERVERS {
        assert_eq!(server.resolve_with(None, || false), Ok(Endpoint::Absent));
    }
}

#[test]
fn a_blank_variable_counts_as_not_set() {
    for server in SERVERS {
        for blank in ["", "  ", "\t\n"] {
            let endpoint = server.resolve_with(Some(blank.into()), || true);

            assert_eq!(endpoint, Ok(Endpoint::Compose(server.compose_url())));
            assert_eq!(
                server.resolve_with(Some(blank.into()), || false),
                Ok(Endpoint::Absent)
            );
        }
    }
}

#[test]
fn the_default_urls_name_the_database_only_compose_creates() {
    for server in SERVERS {
        let url = server.compose_url();

        assert!(url.ends_with("/rupa_bench"), "{url}");
        assert!(
            url.contains(&format!(":{}/", server.compose_port())),
            "{url}"
        );
    }
}

#[test]
fn the_url_or_skip_outcome_follows_the_inputs() {
    for server in SERVERS {
        let configured = server.url_or_skip_with("x", Some("custom://host/db".into()), || false);
        let compose = server.url_or_skip_with("x", None, || true);
        let absent = server.url_or_skip_with("x", None, || false);

        assert_eq!(
            configured,
            Ok(Endpoint::Configured("custom://host/db".to_owned()))
        );
        assert_eq!(compose, Ok(Endpoint::Compose(server.compose_url())));
        assert_eq!(absent, Ok(Endpoint::Absent));
    }
}

#[cfg(unix)]
#[test]
fn url_or_skip_reports_a_variable_that_is_not_unicode() {
    use std::os::unix::ffi::OsStringExt;

    for server in SERVERS {
        let value = OsString::from_vec(vec![0xff]);

        let outcome = server.url_or_skip_with("x", Some(value), || true);

        assert_eq!(
            outcome,
            Err(NotUnicode {
                variable: server.variable()
            })
        );
    }
}

#[test]
fn the_origin_follows_the_endpoint() {
    assert_eq!(
        Endpoint::Configured("u".to_owned()).into_parts(),
        Some((Origin::Configured, "u".to_owned()))
    );
    assert_eq!(
        Endpoint::Compose("u".to_owned()).into_parts(),
        Some((Origin::Compose, "u".to_owned()))
    );
    assert_eq!(Endpoint::Absent.into_parts(), None);
}

#[test]
fn debug_never_shows_a_password() {
    let urls = [
        "postgres://app:s3cret@db/app",
        "mysql://root:s3cret@127.0.0.1:3306/x",
    ];

    for url in urls {
        for endpoint in [
            Endpoint::Configured(url.to_owned()),
            Endpoint::Compose(url.to_owned()),
        ] {
            let shown = format!("{endpoint:?} {:?}", Some(&endpoint));

            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(
                shown.contains("db") || shown.contains("127.0.0.1"),
                "{shown}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn a_variable_that_is_not_unicode_is_an_error() {
    use std::os::unix::ffi::OsStringExt;

    for server in SERVERS {
        let value = OsString::from_vec(vec![0x66, 0xff, 0x6f]);

        let endpoint = server.resolve_with(Some(value), || true);

        assert_eq!(
            endpoint,
            Err(NotUnicode {
                variable: server.variable()
            })
        );
    }
}

#[test]
fn the_skip_message_names_the_command_and_the_variable() {
    let message = Server::Postgres.skip_message("the Postgres cases");

    assert!(message.contains("podman-compose up -d"), "{message}");
    assert!(message.contains("RUPA_BENCH_POSTGRES_URL"), "{message}");
}

#[test]
fn a_closed_port_does_not_answer() {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().expect("address").port();

    assert!(probe(port));

    drop(listener);

    assert!(!probe(port));
}
