//! The cases for a sync repository's streamed methods returning
//! `Result<impl Iterator, E>`, which open their result when called: an
//! error opening it is the `Err`, and the iterator reads the rest.

use rupa::sync::{Portal, Transactional};

use super::super::iterate::{collect, next};
use super::super::sync::add;
use super::super::*;

/// Notes opened when a repository method is called, as rows and as
/// batches.
#[repository]
pub trait OpenedNoteRows {
    #[query(order_by = id)]
    fn every(&self) -> Result<Vec<Note>, DatabaseError>;

    #[query(order_by = id)]
    fn opened(&self) -> Result<impl Iterator<Item = Result<Note, DatabaseError>>, DatabaseError>;

    #[query(order_by = id, batches = $size)]
    fn opened_in_batches(
        &self,
        size: NonZeroUsize,
    ) -> Result<impl Iterator<Item = Result<Vec<Note>, DatabaseError>>, DatabaseError>;

    /// A statement that fails to open on every backend: its table doesn't
    /// exist (and the memory backend runs no raw SQL).
    #[query(sql = "SELECT id, title, pinned FROM conformance.no_such_table")]
    fn missing(&self) -> Result<impl Iterator<Item = Result<Note, DatabaseError>>, DatabaseError>;
}

/// An opened iterator reads every row and batch, on the concrete
/// repository and through `&dyn`; an empty result opens as an empty
/// iterator, one dropped early frees the connection, and a statement that
/// fails to open is the call's `Err`.
pub fn rows_opened_when_called<E: Portal + Transactional>(e: &E) {
    let repo = OpenedNoteRowsRepo::new(e);
    let dynamic: &dyn OpenedNoteRows = &repo;
    let empty = repo.opened().expect("an empty result opens");

    assert!(collect(empty).is_empty());
    assert!(
        collect(
            dynamic
                .opened_in_batches(TWO)
                .expect("an empty result opens")
        )
        .is_empty()
    );
    assert!(repo.missing().is_err(), "a missing table fails to open");
    assert!(dynamic.missing().is_err(), "a missing table fails to open");

    add(e, 5);

    let rows = ok(collect(repo.opened().expect("opens")));
    let batches = ok(collect(repo.opened_in_batches(TWO).expect("opens")));
    let boxed = ok(collect(dynamic.opened().expect("opens")));
    let boxed_batches = ok(collect(dynamic.opened_in_batches(TWO).expect("opens")));

    assert_eq!(titles(rows), numbered(5));
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(titles(boxed), numbered(5));
    assert_eq!(titles(boxed_batches.into_iter().flatten()), numbered(5));

    {
        let mut early = dynamic.opened().expect("opens");

        next(&mut early).expect("a first row").expect("it reads");
    }

    let all = repo.every().expect("runs after the drop");

    assert_eq!(titles(all), numbered(5));
}

/// Opening a result while another is open on the connection, or on a
/// borrowed transaction, fails at the call with `TxError::Busy`, and the
/// open one still reads to its end.
pub fn rows_opened_fail_to_open_when_busy<'e, E>(e: &'e E)
where
    E: Portal + Transactional,
    E::Tx<'e>: Portal,
{
    add(e, 2);

    let repo = OpenedNoteRowsRepo::new(e);
    let dynamic: &dyn OpenedNoteRows = &repo;

    {
        let mut open = repo.opened().expect("opens");
        let first = next(&mut open).expect("a first row");

        assert_eq!(first.expect("it reads").title, "n1");
        assert_busy(repo.opened().map(drop), "opening while a result is open");
        assert_busy(
            dynamic.opened().map(drop),
            "opening through the trait while a result is open",
        );
        assert_eq!(titles(ok(collect(open))), ["n2"]);
    }

    let tx = e.begin().expect("begin");

    {
        let on = dynamic.tx(&tx);
        let open = on.opened().expect("opens on the transaction");

        assert_busy(
            on.opened_in_batches(TWO).map(drop),
            "opening on a transaction while a result is open",
        );
        assert_eq!(titles(ok(collect(open))), numbered(2));
    }

    tx.commit().expect("commit after the result is gone");
}
