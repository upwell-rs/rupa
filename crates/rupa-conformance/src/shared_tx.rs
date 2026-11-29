//! A transaction shared by concurrent futures: statements on one connection
//! that each find the same rollback owed must send it once between them.

use std::fmt::Debug;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use rupa::prelude::*;
use rupa::{AsyncExecutor, AsyncTransaction, AsyncTransactional, AsyncTxConnection};

use crate::fixture::{NewNote, Note};

/// Polls `first` and `second` in turn, each from its first poll, until both
/// finished: two statements in flight on one connection at once.
async fn both<A: Future, B: Future>(first: A, second: B) -> (A::Output, B::Output) {
    let mut first = pin!(first);
    let mut second = pin!(second);
    let mut first_out = None;
    let mut second_out = None;

    poll_fn(|cx| {
        if first_out.is_none()
            && let Poll::Ready(out) = first.as_mut().poll(cx)
        {
            first_out = Some(out);
        }

        if second_out.is_none()
            && let Poll::Ready(out) = second.as_mut().poll(cx)
        {
            second_out = Some(out);
        }

        if first_out.is_none() || second_out.is_none() {
            return Poll::Pending;
        }

        Poll::Ready((
            first_out.take().expect("finished"),
            second_out.take().expect("finished"),
        ))
    })
    .await
}

async fn add<E: AsyncExecutor>(e: &E, title: &str) -> Result<u64, E::Error> {
    insert::<Note>()
        .value(&NewNote {
            title: title.into(),
            pinned: false,
        })
        .affected()
        .execute(e)
        .await
}

async fn has<E: AsyncExecutor>(e: &E, title: &str) -> Result<bool, E::Error> {
    select::<Note>()
        .filter(Note::TITLE.eq(title))
        .exists()
        .execute(e)
        .await
}

/// Two statements polled concurrently on a transaction whose savepoint was
/// dropped, so both find its `ROLLBACK TO` owed: the rollback is sent once
/// (twice, the second would name the released savepoint and abort the
/// transaction), both statements succeed after it, and the transaction
/// commits what it wrote outside the savepoint. For connections shared by
/// reference across tasks; needs the conformance schema.
pub async fn concurrent_owed_rollback<E>(conn: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: Debug,
{
    conn.clean().await.expect("cleaned");

    let tx = conn.begin().await.expect("begun");

    add(&tx, "shared-outer").await.expect("insert");

    let savepoint = tx.begin().await.expect("a savepoint");

    add(&savepoint, "shared-inner").await.expect("insert");
    drop(savepoint);

    assert!(conn.is_dirty(), "the savepoint's rollback is owed");

    let (outer, inner) = both(has(&tx, "shared-outer"), has(&tx, "shared-inner")).await;

    assert!(
        outer.expect("first statement after the owed rollback"),
        "the write outside the savepoint stays"
    );
    assert!(
        !inner.expect("second statement after the owed rollback"),
        "the savepoint's write was rolled back"
    );
    assert!(!conn.is_dirty(), "the rollback was sent");

    add(&tx, "shared-after")
        .await
        .expect("the transaction is not aborted");
    tx.commit().await.expect("committed");

    assert!(
        has(conn, "shared-outer").await.expect("select"),
        "committed"
    );
    assert!(
        has(conn, "shared-after").await.expect("select"),
        "committed"
    );
    assert!(
        !has(conn, "shared-inner").await.expect("select"),
        "rolled back"
    );
}
