use std::num::NonZeroUsize;

use super::*;
use crate::entity::FromRow;
use crate::error::{ResultError, RowError};
use crate::row::{Row, ValueRows};
use crate::value::{SqlType, Value};

/// A one-column row: its `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Id(i64);

impl FromRow for Id {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(id) => Ok(Id(id)),
            _ => Err(RowError::mismatch(0, SqlType::I64, "not an id").into()),
        }
    }
}

type Items<T> = Decode<ValueRows, T, ResultError>;

fn ids(n: i64) -> ValueRows {
    ValueRows::new((1..=n).map(|id| vec![Value::I64(id)]).collect())
}

fn items<T: Fetch>(rows: Result<ValueRows, ResultError>, batch: Option<NonZeroUsize>) -> Items<T> {
    Decode::new(rows, Plan { batch, loads: None })
}

fn size(n: usize) -> Option<NonZeroUsize> {
    NonZeroUsize::new(n)
}

fn lengths<T: AsRef<[Id]>>(items: impl Iterator<Item = Result<T, ResultError>>) -> Vec<usize> {
    items
        .map(|item| item.expect("a batch").as_ref().len())
        .collect()
}

impl<const N: usize> AsRef<[Id]> for Batch<N, Id> {
    fn as_ref(&self) -> &[Id] {
        self
    }
}

#[test]
fn rows_arrive_one_at_a_time_in_order() {
    let items: Vec<Id> = items::<Id>(Ok(ids(3)), None)
        .collect::<Result<_, _>>()
        .expect("every row decodes");

    assert_eq!(items, [Id(1), Id(2), Id(3)]);
}

#[test]
fn batches_hold_their_size_but_the_last() {
    let cases = [
        (5, 2, vec![2, 2, 1]),
        (4, 2, vec![2, 2]),
        (1, 3, vec![1]),
        (0, 2, vec![]),
    ];

    for (rows, batch, expected) in cases {
        let runtime = items::<Vec<Id>>(Ok(ids(rows)), size(batch));

        assert_eq!(
            lengths(runtime),
            expected,
            "{rows} rows in Vec batches of {batch}"
        );
    }

    assert_eq!(
        lengths(items::<Batch<2, Id>>(Ok(ids(5)), size(2))),
        [2, 2, 1]
    );
    assert_eq!(lengths(items::<Batch<3, Id>>(Ok(ids(6)), None)), [3, 3]);
    assert_eq!(
        lengths(items::<Batch<4, Id>>(Ok(ids(0)), size(4))),
        Vec::<usize>::new()
    );
}

#[test]
fn a_batch_keeps_its_rows_in_order() {
    let batches: Vec<Batch<2, Id>> = items(Ok(ids(3)), size(2))
        .collect::<Result<_, _>>()
        .expect("every row decodes");

    assert_eq!(*batches[0], [Id(1), Id(2)]);
    assert_eq!((&batches[0]).into_iter().count(), 2);

    let last = batches.into_iter().nth(1).expect("two batches");

    assert_eq!(last.into_vec(), [Id(3)]);
}

#[test]
fn an_error_opening_the_result_is_the_only_item() {
    let mut items = items::<Id>(Err(ResultError::NotFound), None);

    assert!(matches!(items.next(), Some(Err(ResultError::NotFound))));
    assert!(items.next().is_none());
}

#[test]
fn a_row_that_fails_to_decode_ends_the_result() {
    let rows = ValueRows::new(vec![
        vec![Value::I64(1)],
        vec![Value::I64(2)],
        vec![Value::Bool(true)],
        vec![Value::I64(4)],
    ]);
    let mut batches = items::<Vec<Id>>(Ok(rows), size(3));

    assert!(
        matches!(batches.next(), Some(Err(ResultError::Row(_)))),
        "the interrupted batch is not returned"
    );
    assert!(batches.next().is_none());
}

#[test]
fn streamed_queries_carry_their_batch_size() {
    let select = || crate::builder::raw().sql("SELECT 1").rows::<Vec<Id>>();

    assert_eq!(select().streamed().batch(), None);
    assert_eq!(select().batches(NonZeroUsize::MIN).batch(), size(1));
    assert_eq!(select().batched::<500>().batch(), size(500));
    assert_eq!(select().batched::<7>().clone().batch(), size(7));
    assert_eq!(select().streamed().expect(), crate::query::Expect::Many);
}

#[test]
fn each_item_type_names_its_batching() {
    assert_eq!(<Id as Fetch>::BATCHING, Batching::Row);
    assert_eq!(<Vec<Id> as Fetch>::BATCHING, Batching::Runtime);
    assert_eq!(<Batch<8, Id> as Fetch>::BATCHING, Batching::Fixed(8));
}
