//! The cases of opening a connection, written once and emitted for both
//! modes.

use std::fmt::Debug;
use std::net::TcpListener;

use rupa::DialectId;
use tracing::Level;

use super::capture::Capture;
use super::checkouts::assert_timed_out;
use super::reported::Reported;
use super::{captured_async, captured_sync};

/// What the refused URL holds, which nothing reported may.
const SECRETS: [&str; 5] = [
    "observed-user",
    "observed-password",
    "127.0.0.1",
    "observed-database",
    "://",
];

/// A URL of `dialect` nothing listens at: port 1 of this machine, or a file in
/// a directory that does not exist.
fn refused_url(dialect: DialectId) -> &'static str {
    match dialect {
        DialectId::Postgres => {
            "postgres://observed-user:observed-password@127.0.0.1:1/observed-database"
        }
        DialectId::MySql => "mysql://observed-user:observed-password@127.0.0.1:1/observed-database",
        _ => "sqlite:///observed-user/observed-password/observed-database",
    }
}

/// Checks that a pool whose `acquire_timeout` passes while it connects to a
/// server that never answers warns that connecting was cancelled, and that no
/// connection was free in time. `open` opens a pool of `dialect` with a short
/// timeout.
pub async fn run_observed_connection_timeout<C, E>(
    dialect: DialectId,
    open: impl AsyncFn(String) -> Result<C, E>,
) {
    let capture = Capture::new(Level::TRACE);
    let silent = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = silent.local_addr().expect("an address").port();
    let url = refused_url(dialect).replace(":1/", &format!(":{port}/"));

    let timed_out = captured_async!(capture, { open(url).await.is_err() });
    let reported = Reported::of(&capture).hiding(&SECRETS);
    let [attempt] = &reported.work[..] else {
        panic!("one connection: {reported:?}");
    };

    assert!(timed_out);
    assert_eq!(
        (attempt.what.as_str(), attempt.outcome.as_str()),
        ("connect", "cancelled")
    );
    assert_timed_out(&reported, dialect.as_str(), 1);
}

/// Checks that `open`, which opens a pool whose connections run init
/// statements, reports its first connection and no statement. Returns the pool,
/// in which the caller checks that the statements ran.
pub async fn run_observed_initialized_connection<C, E: Debug>(
    open: impl AsyncFnOnce() -> Result<C, E>,
) -> C {
    let capture = Capture::new(Level::TRACE);

    let opened = captured_async!(capture, { open().await.expect("a pool") });
    let reported = Reported::of(&capture);
    let [connection] = &reported.work[..] else {
        panic!("one connection: {reported:?}");
    };

    assert_eq!(reported.operations(), [""; 0], "{reported:?}");
    assert_eq!(
        (connection.what.as_str(), connection.outcome.as_str()),
        ("connect", "succeeded")
    );

    opened
}

macro_rules! connection_case {
    ($(#[$doc:meta])* $name:ident, $connect:path, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        $(#[$doc])*
        pub $($async)* fn $name<C, E>(
            dialect: DialectId,
            url: &str,
            connect: impl $connect,
        ) {
            let capture = Capture::new(Level::TRACE);

            let (opened, refused) = $captured!(capture, {
                let opened = connect(url.to_owned())$($await)*.is_ok();
                let refused = connect(refused_url(dialect).to_owned())$($await)*.is_err();

                (opened, refused)
            });
            let mut reported = Reported::of(&capture).hiding(&[url]).hiding(&SECRETS);
            let failed = reported.work.pop().expect("two connections");
            let succeeded = reported.work.pop().expect("two connections");

            assert!(opened && refused);
            assert!(reported.work.is_empty(), "{reported:?}");
            assert_eq!(reported.operations(), [""; 0], "{reported:?}");
            assert_eq!(
                (succeeded.what.as_str(), succeeded.outcome.as_str()),
                ("connect", "succeeded")
            );
            assert_eq!(
                (failed.what.as_str(), failed.outcome.as_str()),
                ("connect", "failed")
            );
            assert!(failed.error.is_some());
        }
    };
}

connection_case!(
    /// Checks what `connect` reports about a connection of `dialect` to `url`,
    /// which must work, and about one that is refused.
    run_observed_connection,
    AsyncFn(String) -> Result<C, E>,
    captured_async,
    [async],
    [.await]
);
connection_case!(
    /// [`run_observed_connection`] of a sync driver, which must connect on
    /// this thread.
    run_observed_connection_sync,
    Fn(String) -> Result<C, E>,
    captured_sync,
    [],
    []
);
