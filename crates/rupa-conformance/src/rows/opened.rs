//! The cases for repository streams that open their result before it is
//! read. Here, an async repository's `async fn` streamed methods, opened
//! when awaited: an error opening the result is the `.await`'s `Err`, or,
//! for a bare `impl Stream`, the stream's only item. [`sync`] holds the
//! sync repository's, opened when called.

use rupa::asynchronous::{Portal, Transactional};

use super::asynchronous::add;
use super::poll::{collect, next};
use super::*;

pub mod sync;

/// Notes opened by awaiting a repository method, as rows and as batches,
/// with the error opening them the `Err` or, bare, the first item.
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

    #[query(order_by = id)]
    async fn inline(&self) -> impl Stream<Item = Result<Note, DatabaseError>>;

    /// A statement that fails to open on every backend: its table doesn't
    /// exist (and the memory backend runs no raw SQL).
    #[query(sql = "SELECT id, title, pinned FROM conformance.no_such_table")]
    async fn missing(
        &self,
    ) -> Result<impl Stream<Item = Result<Note, DatabaseError>>, DatabaseError>;

    #[query(sql = "SELECT id, title, pinned FROM conformance.no_such_table")]
    async fn missing_inline(&self) -> impl Stream<Item = Result<Note, DatabaseError>>;
}

/// The one item of `items`, an error.
pub(super) fn only_error<T: Debug>(
    items: Vec<Result<T, DatabaseError>>,
    what: &str,
) -> DatabaseError {
    match <[_; 1]>::try_from(items) {
        Ok([item]) => item.expect_err(what),
        Err(items) => panic!("{what}: expected one error item, got {items:?}"),
    }
}

/// `items` is exactly one `TxError::Busy`.
fn busy_item<T: Debug>(items: Vec<Result<T, DatabaseError>>, what: &str) {
    assert_busy(Err::<(), _>(only_error(items, what)), what);
}

/// An awaited stream reads every row and batch, on the concrete repository
/// and through `&dyn`; an empty result opens as an empty stream, one
/// dropped early frees the connection, and a statement that fails to open
/// fails at the `.await`, or, bare, as the only item.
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
    assert!(collect(repo.inline().await).await.is_empty());
    assert!(collect(dynamic.inline().await).await.is_empty());
    assert!(
        repo.missing().await.is_err(),
        "a missing table fails to open"
    );
    assert!(
        dynamic.missing().await.is_err(),
        "a missing table fails to open"
    );
    only_error(
        collect(repo.missing_inline().await).await,
        "a missing table",
    );
    only_error(
        collect(dynamic.missing_inline().await).await,
        "a missing table",
    );

    add(e, 5).await;

    let rows = ok(collect(repo.opened().await.expect("opens")).await);
    let batches = ok(collect(repo.opened_in_batches(TWO).await.expect("opens")).await);
    let boxed = ok(collect(dynamic.opened().await.expect("opens")).await);
    let boxed_batches = ok(collect(dynamic.opened_in_batches(TWO).await.expect("opens")).await);
    let inline = ok(collect(repo.inline().await).await);
    let boxed_inline = ok(collect(dynamic.inline().await).await);

    assert_eq!(titles(rows), numbered(5));
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(titles(boxed), numbered(5));
    assert_eq!(titles(boxed_batches.into_iter().flatten()), numbered(5));
    assert_eq!(titles(inline), numbered(5));
    assert_eq!(titles(boxed_inline), numbered(5));

    {
        let mut early = dynamic.opened().await.expect("opens");

        next(&mut early)
            .await
            .expect("a first row")
            .expect("it reads");
    }

    {
        let mut early = repo.inline().await;

        next(&mut early)
            .await
            .expect("a first row")
            .expect("it reads");
    }

    let all = repo.every().await.expect("runs after the drop");

    assert_eq!(titles(all), numbered(5));
}

/// Opening a result while another is open on the connection, or on a
/// borrowed transaction, fails at the `.await` with `TxError::Busy` (as
/// the only item, for a bare stream), and the open one still reads to its
/// end.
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
        busy_item(collect(repo.inline().await).await, "a bare stream");
        busy_item(
            collect(dynamic.inline().await).await,
            "a bare stream through the trait",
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
        busy_item(
            collect(on.inline().await).await,
            "a bare stream on a transaction",
        );
        assert_eq!(titles(ok(collect(open).await)), numbered(2));
    }

    tx.commit().await.expect("commit after the stream is gone");
}
