//! The cases for an async repository's `async fn` streamed methods, which
//! open their result when awaited: errors opening it are the `.await`'s
//! `Err`, and the stream reads the rest.

use rupa::asynchronous::{Portal, Transactional};

use super::asynchronous::add;
use super::poll::{collect, next};
use super::*;

/// Notes opened by awaiting a repository method, as rows and as batches.
#[repository]
pub trait OpenedNotes {
    #[query(order_by = id)]
    async fn every(&self) -> Result<Vec<Note>, DatabaseError>;

    #[query(order_by = id)]
    async fn opened(
        &self,
    ) -> Result<impl Stream<Item = Result<Note, DatabaseError>>, DatabaseError>;

    #[query(order_by = id, batches = $size)]
    async fn opened_in_batches(
        &self,
        size: NonZeroUsize,
    ) -> Result<impl Stream<Item = Result<Vec<Note>, DatabaseError>>, DatabaseError>;
}

/// An awaited stream reads every row and batch, on the concrete repository
/// and through `&dyn`; an empty result opens as an empty stream, and one
/// dropped early frees the connection.
pub async fn rows_opened_by_awaiting<E: Portal + Transactional>(e: &E) {
    let repo = OpenedNotesRepo::new(e);
    let dynamic: &dyn OpenedNotes = &repo;
    let empty = repo.opened().await.expect("an empty result opens");
    let empty_batches = dynamic
        .opened_in_batches(TWO)
        .await
        .expect("an empty result opens");

    assert!(collect(empty).await.is_empty());
    assert!(collect(empty_batches).await.is_empty());

    add(e, 5).await;

    let rows = ok(collect(repo.opened().await.expect("opens")).await);
    let batches = ok(collect(repo.opened_in_batches(TWO).await.expect("opens")).await);
    let boxed = ok(collect(dynamic.opened().await.expect("opens")).await);
    let boxed_batches = ok(collect(dynamic.opened_in_batches(TWO).await.expect("opens")).await);

    assert_eq!(titles(rows), numbered(5));
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(titles(boxed), numbered(5));
    assert_eq!(titles(boxed_batches.into_iter().flatten()), numbered(5));

    {
        let mut early = dynamic.opened().await.expect("opens");

        next(&mut early)
            .await
            .expect("a first row")
            .expect("it reads");
    }

    let all = repo.every().await.expect("runs after the drop");

    assert_eq!(titles(all), numbered(5));
}

/// Opening a result while another is open on the connection, or on a
/// borrowed transaction, fails at the `.await` with `TxError::Busy`, and
/// the open one still reads to its end.
pub async fn rows_opened_fail_to_open_when_busy<'e, E>(e: &'e E)
where
    E: Portal + Transactional,
    E::Tx<'e>: Portal,
{
    add(e, 2).await;

    let repo = OpenedNotesRepo::new(e);
    let dynamic: &dyn OpenedNotes = &repo;

    {
        let mut open = repo.opened().await.expect("opens");
        let first = next(&mut open).await.expect("a first row");

        assert_eq!(first.expect("it reads").title, "n1");
        assert_busy(
            repo.opened().await.map(drop),
            "opening while a stream is open",
        );
        assert_busy(
            dynamic.opened().await.map(drop),
            "opening through the trait while a stream is open",
        );
        assert_eq!(titles(ok(collect(open).await)), ["n2"]);
    }

    let tx = e.begin().await.expect("begin");

    {
        let on = dynamic.tx(&tx);
        let open = on.opened().await.expect("opens on the transaction");

        assert_busy(
            on.opened_in_batches(TWO).await.map(drop),
            "opening on a transaction while a stream is open",
        );
        assert_eq!(titles(ok(collect(open).await)), numbered(2));
    }

    tx.commit().await.expect("commit after the stream is gone");
}
