//! The first row or batch, which opening a cursor reads: a query that fails
//! on it.

use rupa::core::Expect;
use rupa::prelude::*;
use rupa::sync::{Portal, Transaction, Transactional, TxConnection};
use rupa_driver_postgres::{PgError, PgExecutor};

use crate::{TWO, divided_by_zero, last_statement, open_cursors};

/// A view of one row, whose `share` divides by a column that is 0.
const SHARES: &str = "CREATE TABLE divisors (id bigint PRIMARY KEY, by bigint NOT NULL); \
     INSERT INTO divisors VALUES (1, 0); \
     CREATE VIEW shares AS SELECT id, 1 / by AS share FROM divisors";

/// A row of the `shares` view.
#[derive(Debug, Entity)]
#[entity(table = "shares")]
struct Share {
    #[id]
    id: i64,
    share: i64,
}

/// A query the server fails to run for its first row does not open a
/// cursor, and its stream yields the error once. Its prepared statement is
/// not kept. The server closes a declared cursor itself, so no `CLOSE`
/// follows the failed `FETCH`.
pub fn a_query_that_fails_on_its_first_row_fails_to_open(
    exec: &PgExecutor,
    observer: &mut postgres::Client,
    pid: i32,
) {
    let query = || select::<Share>().order_by(Share::ID.asc());

    observer.batch_execute(SHARES).expect("create the view");
    exec.statement_cache().clear();

    let opened = exec
        .cursor(query().all().into_statement(), Expect::Many, None)
        .map(drop);
    let rows: Vec<Result<Share, PgError>> = query().streamed().execute(&exec).collect();

    assert!(divided_by_zero(&opened), "{opened:?}");
    assert!(
        matches!(&rows[..], [row] if divided_by_zero(row)),
        "{rows:?}"
    );
    assert_eq!(
        exec.statement_cache().len(),
        0,
        "a failed statement is kept"
    );
    assert!(!exec.is_dirty());

    let tx = exec.begin().expect("begin");
    let batches: Vec<_> = query().batches(TWO).execute(&tx).collect();
    let last = last_statement(observer, pid);

    assert!(
        matches!(&batches[..], [batch] if divided_by_zero(batch)),
        "{batches:?}"
    );
    assert!(last.starts_with("FETCH 2 FROM \"rupa_"), "{last}");
    assert_eq!(
        exec.statement_cache().len(),
        0,
        "a failed statement is kept"
    );
    tx.rollback().expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec), 0);
}
