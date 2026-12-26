//! Models with `#[loaded]` or joined rows written with plain sync calls on a
//! real Postgres (Docker). The conformance suite covers other writes, as async
//! code.

mod common;

use common::Server;
use rupa_conformance::{POSTGRES_DDL, joined_writes_sync, loaded_writes_sync};
use rupa_driver_postgres::PgExecutor;

#[test]
fn a_model_writes_its_nested_rows() {
    let server = Server::start();
    let mut exec = PgExecutor::new(server.client());

    exec.client()
        .batch_execute(POSTGRES_DDL)
        .expect("reset schema");

    loaded_writes_sync(&exec);
    joined_writes_sync(&exec);
}
