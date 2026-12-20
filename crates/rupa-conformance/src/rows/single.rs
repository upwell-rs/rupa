//! The case for one connection shared as a pool of one (`Database::single`),
//! whose streams wait instead of failing with `Busy`.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::Poll;

use rupa::Database;
use rupa::asynchronous::{Transaction, Transactional};

use super::poll::{collect, next};
use super::*;

/// Whether `future`'s next poll leaves it pending.
async fn pending<F: Future>(mut future: Pin<&mut F>) -> bool {
    poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx).is_pending())).await
}

/// A stream holds the one connection until it is dropped: a statement
/// and a transaction beside it wait instead of failing with `Busy`, and
/// run once it is gone; a stream dropped early frees the connection.
pub async fn rows_hold_a_single_connection(db: &Database) {
    asynchronous::add(db, 3).await;

    let mut open = every_note().execute(db);
    let first = next(&mut open).await.expect("a first row");
    let mut beside = pin!(select::<Note>().all().execute(db));
    let mut begin = pin!(db.begin());

    assert_eq!(first.expect("it reads").title, "n1");
    assert_eq!(db.status().idle, 0, "the stream holds the connection");
    assert!(pending(beside.as_mut()).await, "a statement waits");
    assert!(pending(begin.as_mut()).await, "a transaction waits");
    assert_eq!(titles(ok(collect(open).await)), ["n2", "n3"]);
    assert_eq!(beside.await.expect("runs once the stream is gone").len(), 3);

    let tx = begin.await.expect("begins once the statement is done");

    tx.commit().await.expect("commit");

    {
        let mut early = notes_in_twos().execute(db);

        next(&mut early)
            .await
            .expect("a first batch")
            .expect("it reads");
    }

    assert_eq!(
        db.status().idle,
        1,
        "dropped early, it frees the connection"
    );
    assert_eq!(
        titles(ok(collect(every_note().execute(db)).await)),
        numbered(3)
    );
}
