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
