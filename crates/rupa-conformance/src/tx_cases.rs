//! The transaction cases every driver must pass.

use super::*;

fn note(title: &str) -> NewNote {
    NewNote {
        title: title.into(),
        pinned: false,
    }
}

async fn titles<E: Executor>(e: &E) -> Vec<String> {
    let notes = select::<Note>()
        .order_by(Note::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("select");
    notes.into_iter().map(|n| n.title).collect()
}

async fn add<E: Executor>(e: &E, title: &str) {
    insert::<Note>()
        .values(&note(title))
        .affected()
        .execute(e)
        .await
        .expect("insert");
}

/// The total of a page past the end is counted on the transaction, which
/// sees its own uncommitted rows: both statements run on its connection.
pub async fn tx_paged_counts_on_the_transaction<E: Transactional>(e: &E) {
    async fn past_the_end<X: Executor>(x: &X) -> Paged<Note> {
        select::<Note>()
            .order_by(Note::ID.asc())
            .page(Page::new(2, 10))
            .paged()
            .execute(x)
            .await
            .expect("a page")
    }

    add(e, "kept").await;

    let tx = e.begin().await.unwrap();

    add(&tx, "a").await;
    add(&tx, "b").await;

    let inside = past_the_end(&tx).await;

    assert!(inside.items.is_empty());
    assert_eq!(inside.total, 3, "counted on the transaction");
    tx.rollback().await.unwrap();
    assert_eq!(past_the_end(e).await.total, 1);
}

/// An error type for closure transactions: a database error, or a
/// deliberate abort.
#[derive(Debug)]
enum Abort<X> {
    Db(#[allow(dead_code)] X),
    Explicit,
}

impl<X> From<X> for Abort<X> {
    fn from(e: X) -> Self {
        Abort::Db(e)
    }
}

pub async fn tx_commit_persists<E: Transactional>(e: &E) {
    let tx = e.begin().await.unwrap();
    add(&tx, "a").await;
    tx.commit().await.unwrap();
    assert_eq!(titles(e).await, ["a"]);
}

pub async fn tx_rollback_discards<E: Transactional>(e: &E) {
    add(e, "kept").await;
    let tx = e.begin().await.unwrap();
    add(&tx, "gone").await;
    assert_eq!(
        titles(&tx).await,
        ["kept", "gone"],
        "a tx sees its own writes"
    );
    tx.rollback().await.unwrap();
    assert_eq!(titles(e).await, ["kept"]);
}

pub async fn tx_drop_rolls_back<E: Transactional>(e: &E) {
    {
        let tx = e.begin().await.unwrap();
        add(&tx, "gone").await;
    }
    assert!(
        titles(e).await.is_empty(),
        "a dropped tx must not leave its writes behind"
    );
}

pub async fn tx_is_an_executor<E: Transactional>(e: &E) {
    /// Generic over any async executor: works on a connection or a tx.
    async fn count<X: Executor>(x: &X) -> usize {
        select::<Note>().all().execute(x).await.unwrap().len()
    }
    let tx = e.begin().await.unwrap();
    add(&tx, "a").await;
    assert_eq!(count(&tx).await, 1);
    tx.commit().await.unwrap();
    assert_eq!(count(e).await, 1);
}

pub async fn tx_nested_rollback_keeps_outer<E: Transactional>(e: &E) {
    let outer = e.begin().await.unwrap();
    add(&outer, "outer").await;
    let inner = outer.begin().await.unwrap();
    add(&inner, "inner").await;
    inner.rollback().await.unwrap();
    add(&outer, "after").await;
    outer.commit().await.unwrap();
    assert_eq!(titles(e).await, ["outer", "after"]);
}

pub async fn tx_nested_drop_keeps_outer<E: Transactional>(e: &E) {
    let outer = e.begin().await.unwrap();
    add(&outer, "outer").await;
    {
        let inner = outer.begin().await.unwrap();
        add(&inner, "inner").await;
    }
    assert_eq!(
        titles(&outer).await,
        ["outer"],
        "the dropped savepoint is rolled back"
    );
    outer.commit().await.unwrap();
    assert_eq!(titles(e).await, ["outer"]);
}

pub async fn tx_nested_commit_outer_rollback<E: Transactional>(e: &E) {
    let outer = e.begin().await.unwrap();
    let inner = outer.begin().await.unwrap();
    add(&inner, "inner").await;
    inner.commit().await.unwrap();
    assert_eq!(titles(&outer).await, ["inner"]);
    outer.rollback().await.unwrap();
    assert!(
        titles(e).await.is_empty(),
        "committing a savepoint does not commit the outer tx"
    );
}

pub async fn tx_closure_commits_or_rolls_back<E: Transactional>(e: &E) {
    let ok: Result<u64, Abort<E::Error>> = e
        .transaction(async |tx: &E::Tx<'_>| {
            Ok(insert::<Note>()
                .values(&note("ok"))
                .affected()
                .execute(tx)
                .await?)
        })
        .await;
    assert_eq!(ok.unwrap(), 1);

    let aborted: Result<(), Abort<E::Error>> = e
        .transaction(async |tx: &E::Tx<'_>| {
            insert::<Note>()
                .values(&note("aborted"))
                .affected()
                .execute(tx)
                .await?;
            Err(Abort::Explicit)
        })
        .await;
    assert!(matches!(aborted, Err(Abort::Explicit)));
    assert_eq!(titles(e).await, ["ok"]);
}

/// Requesting it must be an error, never silently ignored.
pub async fn tx_read_only_rejects_writes<E: Transactional>(e: &E) {
    add(e, "a").await;
    if !e.dialect().supports(Capability::ReadOnlyTransactions) {
        assert!(
            e.begin_with(TxOptions::default().read_only())
                .await
                .is_err()
        );
        assert_eq!(titles(e).await, ["a"]);
        return;
    }

    let tx = e
        .begin_with(TxOptions::default().read_only())
        .await
        .unwrap();
    assert_eq!(titles(&tx).await, ["a"], "reads work");
    let write = insert::<Note>()
        .values(&note("b"))
        .affected()
        .execute(&tx)
        .await;
    assert!(
        write.is_err(),
        "writes in a read-only transaction must fail"
    );
    tx.rollback().await.unwrap();
    assert_eq!(titles(e).await, ["a"]);
}

/// A transaction that declares its write up front reads, writes, nests
/// savepoints and commits like any other.
pub async fn tx_write_intent_reads_then_writes<E: Transactional>(e: &E) {
    add(e, "a").await;
    let tx = e
        .begin_with(TxOptions::default().write())
        .await
        .expect("a write transaction begins");

    assert_eq!(titles(&tx).await, ["a"], "reads work");

    add(&tx, "b").await;
    let inner = tx.begin().await.expect("a savepoint opens");
    add(&inner, "gone").await;
    inner.rollback().await.expect("the savepoint rolls back");
    let inner = tx.begin().await.expect("a savepoint opens");
    add(&inner, "c").await;
    inner.commit().await.expect("the savepoint is released");
    tx.commit().await.expect("committed");

    assert_eq!(titles(e).await, ["a", "b", "c"]);
}

pub async fn tx_options_on_nested_are_rejected<E: Transactional>(e: &E) {
    let tx = e.begin().await.unwrap();
    let rejected = tx
        .begin_with(TxOptions::default().read_only())
        .await
        .is_err();
    assert!(
        rejected,
        "options on a savepoint must be an error, not ignored"
    );
    tx.rollback().await.unwrap();
}

pub async fn tx_isolation_levels<E: Transactional>(e: &E) {
    for level in [
        IsolationLevel::ReadCommitted,
        IsolationLevel::RepeatableRead,
        IsolationLevel::Serializable,
    ] {
        let tx = e
            .begin_with(TxOptions::default().isolation(level))
            .await
            .unwrap();
        add(&tx, "x").await;
        tx.commit().await.unwrap();
    }

    assert_eq!(titles(e).await.len(), 3);
}

pub async fn tx_sequential_after_drop<E: Transactional>(e: &E) {
    drop(e.begin().await.unwrap());
    let tx = e.begin().await.unwrap();
    add(&tx, "second").await;
    tx.commit().await.unwrap();
    let tx = e.begin().await.unwrap();
    let inner = tx.begin().await.unwrap();
    add(&inner, "nested").await;
    drop(inner);
    drop(tx);
    assert_eq!(titles(e).await, ["second"]);
}

pub async fn tx_one_top_level_per_connection<E: Transactional>(e: &E) {
    let first = e.begin().await.expect("a first transaction");

    add(&first, "first").await;

    let second = e.begin().await;

    assert!(
        second.is_err(),
        "a second BEGIN on the connection would commit or join the first"
    );

    drop(second);
    first.rollback().await.expect("rollback");

    assert!(
        titles(e).await.is_empty(),
        "the refused BEGIN must not commit the first transaction"
    );

    let after = e.begin().await.expect("a transaction once the first ended");
    let child = after.begin().await.expect("a savepoint");

    assert!(
        after.begin().await.is_err(),
        "a sibling savepoint would share the first's name"
    );

    child.rollback().await.expect("savepoint rollback");
    drop(
        after
            .begin()
            .await
            .expect("a savepoint once the first ended"),
    );
    after.rollback().await.expect("rollback");
}
