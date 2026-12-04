//! Streamed repository methods: the unboxed twins on a concrete repository,
//! the boxed trait methods, erased executors, single connections, a sync
//! connection under an async trait (one `CannotStream` error through the
//! trait), methods that open their result when called or awaited, and
//! mocks.

use std::future::poll_fn;
use std::iter;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use rupa::asynchronous::SingleConnection;
use rupa::fetch::Stream;
use rupa::{Batch, Database, DynRepository, TxError};

use super::*;

#[repository]
pub trait UserRows {
    #[query(filter = active == $active, order_by = id)]
    fn active(&self, active: bool) -> Result<Vec<User>, AppError>;

    #[query(order_by = id)]
    fn each(&self) -> impl Iterator<Item = Result<User, AppError>>;

    #[query(order_by = id, batches = $size)]
    fn in_batches(&self, size: NonZeroUsize) -> impl Iterator<Item = Result<Vec<User>, AppError>>;

    #[query(order_by = id)]
    fn in_pairs(&self) -> impl Iterator<Item = Result<Batch<2, User>, AppError>>;

    #[query(filter = email like $pattern, order_by = id)]
    fn opened(
        &self,
        pattern: &str,
    ) -> Result<impl Iterator<Item = Result<User, AppError>>, AppError>;
}

#[repository]
pub trait AsyncUserRows: Send + Sync {
    #[query(filter = id == $id)]
    async fn by_id(&self, id: i64) -> Result<Option<User>, AppError>;

    #[query(filter = email like $pattern, order_by = id)]
    fn matching(&self, pattern: &str) -> impl Stream<Item = Result<User, AppError>>;

    #[query(filter = email like $pattern, order_by = id)]
    async fn opened(
        &self,
        pattern: &str,
    ) -> Result<impl Stream<Item = Result<User, AppError>>, AppError>;

    #[query(filter = email like $pattern, order_by = id)]
    async fn opened_inline(&self, pattern: &str) -> impl Stream<Item = Result<User, AppError>>;
}

fn ids(users: impl IntoIterator<Item = Result<User, AppError>>) -> Vec<i64> {
    users
        .into_iter()
        .map(|u| u.expect("every row reads").id)
        .collect()
}

async fn stream_ids<S: Stream<Item = Result<User, AppError>> + Unpin>(users: S) -> Vec<i64> {
    ids(drain(users).await)
}

async fn drain<T, S: Stream<Item = T> + Unpin>(mut items: S) -> Vec<T> {
    let mut out = Vec::new();

    while let Some(item) = poll_fn(|cx| Pin::new(&mut items).poll_next(cx)).await {
        out.push(item);
    }

    out
}

/// Whether `items` is exactly one `TxError::CannotStream`.
fn refused<T>(items: &[Result<T, AppError>]) -> bool {
    matches!(
        items,
        [Err(AppError::Db(e))] if matches!(e.downcast_ref::<TxError>(), Some(TxError::CannotStream))
    )
}

/// A stream of what an iterator yields, each item ready at once.
struct Ready<I>(I);

impl<I: Iterator + Unpin> Stream for Ready<I> {
    type Item = I::Item;

    fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<I::Item>> {
        Poll::Ready(self.get_mut().0.next())
    }
}

/// A hand-written `UserRows` and `AsyncUserRows` over a `Vec`: its streamed
/// methods return `impl Iterator` and `impl Stream`, which `#[repository]`
/// boxes into the trait's `RepoIter` and `RepoStream`. `opened` and
/// `matching` filter by a borrow of their `pattern` argument.
struct FakeRows(Vec<User>);

#[repository]
impl UserRows for FakeRows {
    fn active(&self, active: bool) -> Result<Vec<User>, AppError> {
        Ok(self
            .0
            .iter()
            .filter(|u| u.active == active)
            .cloned()
            .collect())
    }

    fn each(&self) -> impl Iterator<Item = Result<User, AppError>> {
        self.0.iter().cloned().map(Ok)
    }

    fn in_batches(&self, size: NonZeroUsize) -> impl Iterator<Item = Result<Vec<User>, AppError>> {
        self.0.chunks(size.get()).map(|c| Ok(c.to_vec()))
    }

    fn in_pairs(&self) -> impl Iterator<Item = Result<Batch<2, User>, AppError>> {
        iter::empty()
    }

    fn opened(
        &self,
        pattern: &str,
    ) -> Result<impl Iterator<Item = Result<User, AppError>>, AppError> {
        let suffix = pattern.trim_start_matches('%');

        if suffix.is_empty() {
            return Err(AppError::Db(TxError::CannotStream.into()));
        }

        Ok(self
            .0
            .iter()
            .filter(move |u| u.email.ends_with(suffix))
            .cloned()
            .map(Ok))
    }
}

#[repository]
impl AsyncUserRows for FakeRows {
    async fn by_id(&self, id: i64) -> Result<Option<User>, AppError> {
        Ok(self.0.iter().find(|u| u.id == id).cloned())
    }

    fn matching(&self, pattern: &str) -> impl Stream<Item = Result<User, AppError>> {
        let suffix = pattern.trim_start_matches('%');

        Ready(
            self.0
                .iter()
                .filter(move |u| u.email.ends_with(suffix))
                .cloned()
                .map(Ok),
        )
    }

    async fn opened(
        &self,
        pattern: &str,
    ) -> Result<impl Stream<Item = Result<User, AppError>>, AppError> {
        Ok(self.matching(pattern))
    }

    async fn opened_inline(&self, pattern: &str) -> impl Stream<Item = Result<User, AppError>> {
        self.matching(pattern)
    }
}

#[test]
fn a_repository_over_an_erased_executor_streams_unboxed_and_through_the_trait() {
    let db = rupa::sync::BoxExecutor::new(user_db());
    let users = UserRowsRepo::new(&db);
    let injected: Arc<dyn UserRows> =
        <dyn UserRows>::over(Arc::new(rupa::sync::BoxExecutor::new(user_db())));

    let active = users.active(true).expect("a buffered method runs");

    assert_eq!(active.iter().map(|u| u.id).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(ids(users.each()), [1, 2, 3]);
    assert_eq!(ids(injected.each()), [1, 2, 3]);
}

#[test]
fn a_sync_repository_streams_rows_and_batches_unboxed_and_through_the_trait() {
    let db = user_db();
    let users = UserRowsRepo::new(&db);
    let two = NonZeroUsize::new(2).expect("2 is nonzero");
    let dynamic: &dyn UserRows = &users;

    let batches: Vec<usize> = users
        .in_batches(two)
        .map(|b| b.expect("batch reads").len())
        .collect();
    let pairs: Vec<usize> = dynamic
        .in_pairs()
        .map(|b| b.expect("batch reads").len())
        .collect();

    assert_eq!(ids(users.each()), [1, 2, 3]);
    assert_eq!(ids(dynamic.each()), [1, 2, 3]);
    assert_eq!(batches, [2, 1]);
    assert_eq!(pairs, [2, 1]);
}

#[test]
fn an_async_repository_streams_on_a_sync_transaction() {
    let db = user_db();
    let users = AsyncUserRowsRepo::new(&db);

    pollster::block_on(async {
        let tx = users.open_tx(None).await.expect("begin");

        assert_eq!(stream_ids(tx.matching("%@x")).await, [1, 2, 3]);
        assert_eq!(
            tx.by_id(2).await.expect("by_id runs").map(|u| u.id),
            Some(2)
        );
        tx.commit().await.expect("commit");
    });
}

#[test]
fn an_injected_trait_object_on_a_connection_streams_boxed() {
    let users: Arc<dyn AsyncUserRows> = <dyn AsyncUserRows>::over(Arc::new(async_user_db()));

    pollster::block_on(async {
        assert_eq!(stream_ids(users.matching("%z%")).await, Vec::<i64>::new());
        assert_eq!(stream_ids(users.matching("%a%")).await, [1]);
    });
}

#[test]
fn an_async_trait_object_over_an_erased_executor_streams() {
    let users: Arc<dyn AsyncUserRows> = <dyn AsyncUserRows>::over(Arc::new(
        rupa::asynchronous::BoxExecutor::new(async_user_db()),
    ));

    pollster::block_on(async {
        assert_eq!(stream_ids(users.matching("%@x")).await, [1, 2, 3]);
    });
}

/// A `SingleConnection` lends its portal through the trait, as itself and
/// erased in a `Database::single`: the stream holds the connection, and a
/// method after it runs once it is dropped.
#[test]
fn an_async_trait_object_over_a_single_connection_streams() {
    let single = SingleConnection::new(async_user_db());
    let concrete = AsyncUserRowsRepo::new(&single);
    let shared: Arc<dyn AsyncUserRows> =
        <dyn AsyncUserRows>::over(Arc::new(SingleConnection::new(async_user_db())));
    let database: Arc<dyn AsyncUserRows> =
        <dyn AsyncUserRows>::over(Arc::new(Database::single(async_user_db())));

    pollster::block_on(async {
        assert_eq!(stream_ids(concrete.matching("%@x")).await, [1, 2, 3]);
        assert_eq!(stream_ids(shared.matching("%@x")).await, [1, 2, 3]);
        assert_eq!(stream_ids(database.matching("%@x")).await, [1, 2, 3]);
        assert_eq!(
            database
                .by_id(2)
                .await
                .expect("by_id runs once the stream is gone")
                .map(|u| u.id),
            Some(2)
        );
    });
}

/// A sync connection's cursor isn't `Send`, so an async trait object over
/// one yields one `CannotStream` error.
#[test]
fn an_async_trait_object_over_a_sync_connection_yields_one_error() {
    let sync: Arc<dyn AsyncUserRows> = <dyn AsyncUserRows>::over(Arc::new(user_db()));

    pollster::block_on(async {
        let on_a_sync_connection = drain(sync.matching("%")).await;

        assert!(refused(&on_a_sync_connection), "{on_a_sync_connection:?}");
        assert_eq!(
            sync.by_id(2)
                .await
                .expect("by_id runs on the sync connection")
                .map(|u| u.id),
            Some(2)
        );
    });
}

/// An awaited streamed method opens its result at the `.await`: on an async
/// connection, a sync one and through the trait, with an empty result
/// `Ok` and empty.
#[test]
fn an_awaited_stream_opens_unboxed_and_through_the_trait() {
    let awaited = async_user_db();
    let sync = user_db();
    let on_awaited = AsyncUserRowsRepo::new(&awaited);
    let on_sync = AsyncUserRowsRepo::new(&sync);
    let injected: Arc<dyn AsyncUserRows> =
        <dyn AsyncUserRows>::over(Arc::new(Database::single(async_user_db())));

    pollster::block_on(async {
        let unboxed = on_awaited.opened("%@x").await.expect("opens");
        let on_a_sync_connection = on_sync.opened("%@x").await.expect("opens");
        let boxed = injected.opened("%@x").await.expect("opens");

        assert_eq!(stream_ids(unboxed).await, [1, 2, 3]);
        assert_eq!(stream_ids(on_a_sync_connection).await, [1, 2, 3]);
        assert_eq!(stream_ids(boxed).await, [1, 2, 3]);

        let empty = injected.opened("%z%").await.expect("an empty result opens");

        assert!(stream_ids(empty).await.is_empty());
    });
}

/// Opening fails at the `.await`, not as an item: a sync connection's
/// cursor isn't `Send`, so through the trait it can't stream.
#[test]
fn an_awaited_stream_that_cannot_open_fails_at_the_await() {
    let sync: Arc<dyn AsyncUserRows> = <dyn AsyncUserRows>::over(Arc::new(user_db()));

    pollster::block_on(async {
        let Err(AppError::Db(error)) = sync.opened("%").await else {
            panic!("expected the open error from the .await");
        };

        assert!(
            matches!(error.downcast_ref::<TxError>(), Some(TxError::CannotStream)),
            "{error:?}"
        );
    });
}

/// A sync streamed method returning `Result<impl Iterator, E>` opens its
/// result when called: unboxed and through the trait, with an empty result
/// `Ok` and empty, and an error opening it (`Busy`, beside an open result)
/// the `Err`.
#[test]
fn an_opened_iterator_opens_when_called() {
    let db = user_db();
    let users = UserRowsRepo::new(&db);
    let dynamic: &dyn UserRows = &users;

    assert_eq!(ids(users.opened("%@x").expect("opens")), [1, 2, 3]);
    assert_eq!(ids(dynamic.opened("%@x").expect("opens")), [1, 2, 3]);
    assert!(ids(dynamic.opened("%z%").expect("an empty result opens")).is_empty());

    let mut open = users.opened("%@x").expect("opens");

    assert_eq!(open.next().map(|u| u.expect("a row").id), Some(1));

    let Err(AppError::Db(error)) = dynamic.opened("%@x") else {
        panic!("expected the open error from the call");
    };

    assert!(format!("{error:?}").contains("Busy"), "{error:?}");
    assert_eq!(ids(open), [2, 3]);
}

/// An `async fn` returning a bare `impl Stream` opens its result at the
/// `.await`; with no `Result`, an error opening it is the only item.
#[test]
fn an_awaited_bare_stream_yields_its_open_error_as_its_only_item() {
    let awaited = async_user_db();
    let on_awaited = AsyncUserRowsRepo::new(&awaited);
    let injected: Arc<dyn AsyncUserRows> =
        <dyn AsyncUserRows>::over(Arc::new(Database::single(async_user_db())));
    let sync: Arc<dyn AsyncUserRows> = <dyn AsyncUserRows>::over(Arc::new(user_db()));

    pollster::block_on(async {
        assert_eq!(
            stream_ids(on_awaited.opened_inline("%@x").await).await,
            [1, 2, 3]
        );
        assert_eq!(
            stream_ids(injected.opened_inline("%@x").await).await,
            [1, 2, 3]
        );
        assert!(
            stream_ids(injected.opened_inline("%z%").await)
                .await
                .is_empty()
        );

        let cannot = drain(sync.opened_inline("%").await).await;

        assert!(refused(&cannot), "{cannot:?}");
    });
}

#[test]
fn a_mock_streams_from_a_vec() {
    let fake = FakeRows(vec![
        User {
            id: 1,
            email: "a@x".into(),
            active: true,
        },
        User {
            id: 2,
            email: "b@y".into(),
            active: false,
        },
    ]);
    let users: &dyn UserRows = &fake;
    let async_users: &dyn AsyncUserRows = &fake;
    let two = NonZeroUsize::new(2).expect("2 is nonzero");

    let batches: Vec<usize> = users
        .in_batches(two)
        .map(|b| b.expect("a batch").len())
        .collect();

    assert_eq!(ids(users.each()), [1, 2]);
    assert_eq!(batches, [2]);
    assert_eq!(users.in_pairs().count(), 0);
    assert_eq!(ids(users.opened("%@y").expect("opens")), [2]);
    assert!(matches!(users.opened("%"), Err(AppError::Db(_))));
    pollster::block_on(async {
        assert_eq!(stream_ids(async_users.matching("%@y")).await, [2]);
        assert_eq!(
            stream_ids(async_users.opened("%@y").await.expect("opens")).await,
            [2]
        );
        assert_eq!(
            stream_ids(async_users.opened_inline("%@y").await).await,
            [2]
        );
        assert_eq!(
            async_users.by_id(1).await.expect("by_id").map(|u| u.id),
            Some(1)
        );
    });
}

#[test]
fn a_mock_iterator_borrows_its_str_argument() {
    let fake = FakeRows(vec![
        User {
            id: 1,
            email: "a@x".into(),
            active: true,
        },
        User {
            id: 2,
            email: "b@y".into(),
            active: false,
        },
        User {
            id: 3,
            email: "c@y".into(),
            active: true,
        },
    ]);
    let users: &dyn UserRows = &fake;
    let async_users: &dyn AsyncUserRows = &fake;
    let pattern = format!("%@{}", "y");

    let opened = users.opened(&pattern).expect("opens");
    let matching = async_users.matching(&pattern);

    assert_eq!(ids(opened), [2, 3]);
    pollster::block_on(async {
        assert_eq!(stream_ids(matching).await, [2, 3]);
        assert_eq!(
            stream_ids(async_users.opened_inline(&pattern).await).await,
            [2, 3]
        );
    });
}
