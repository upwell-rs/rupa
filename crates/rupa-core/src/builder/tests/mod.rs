//! Tests of what inserts and updates give for a shape and for a model with
//! nested rows: what they run, and what they refuse before anything is sent.

use super::{
    InsertRows, InsertValue, UpdateBuilder, UpdateValue, insert, insert_all_nested, insert_nested,
    update, update_nested,
};
use crate::capability::{CanInsert, Insertable, Keyed, Updatable, insert_row, update_row};
use crate::dialect::DialectId;
use crate::entity::{Entity, FromRow, Relation};
use crate::error::{ResultError, WriteError};
use crate::exec::graph::tests::{Conn, Events, Held, Order, Orders, Tokens, lines, order};
use crate::exec::{ExecError, Execute, InsertOf, UpdateOf, Write, now};
use crate::ir::SourceId;
use crate::key::{KeyError, KeyWriter};
use crate::model::Handles;
use crate::prepared::RowRefs;
use crate::row::Row;
use crate::value::{Value, ValueRef};

/// Makes each table an entity that can be inserted into, with this id type.
/// Its rows hold nothing.
macro_rules! entities {
    ($($entity:ident: $id:ty = $none:expr),+ $(,)?) => {$(
        impl CanInsert for $entity {}

        impl FromRow for $entity {
            fn from_row(_row: &dyn Row) -> Result<Self, ResultError> {
                Ok(Self)
            }
        }

        impl Entity for $entity {
            type Id = $id;
            type IdRef<'a> = &'a $id;

            fn id(&self) -> &$id {
                const NONE: &$id = &$none;

                NONE
            }

            fn to_values(&self) -> Vec<Value> {
                Vec::new()
            }
        }
    )+};
}

// `Events` breaks the contract of `Entity`: it names no key column.
entities!(Orders: i64 = 0, Tokens: String = String::new(), Events: i64 = 0);

/// A patch of a note whose key identifies no row.
struct Refused;

impl Updatable<Orders> for Refused {
    type Key = Keyed<i64>;

    const SET_COLUMNS: &'static [&'static str] = &["note"];

    fn write_key<'k>(&'k self, _key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        Err(KeyError::Missing)
    }

    fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>> {
        [Some(ValueRef::Text("gift"))].into_iter()
    }
}

/// An insert and update shape of a note that gives this many values for it.
/// Only one keeps the contract of [`Insertable`] and [`Updatable`].
struct Notes(usize);

impl Updatable<Orders> for Notes {
    type Key = Keyed<i64>;

    const SET_COLUMNS: &'static [&'static str] = &["note"];

    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(&7_i64);

        Ok(())
    }

    fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>> {
        std::iter::repeat_n(Some(ValueRef::Text("gift")), self.0)
    }
}

impl Insertable<Orders> for Notes {
    const INSERT_COLUMNS: &'static [&'static str] = &["note"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        std::iter::repeat_n(ValueRef::Text("gift"), self.0)
    }
}

/// The insert shape of an order's id. Without one it breaks the contract of
/// [`Insertable`]: it gives no value for its column.
struct NewOrder(Option<i64>);

impl Insertable<Orders> for NewOrder {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        self.0.map(ValueRef::I64).into_iter()
    }
}

/// The insert shape of an order whose id the database generates.
struct Gift;

impl Insertable<Orders> for Gift {
    const INSERT_COLUMNS: &'static [&'static str] = &["note"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::Text("gift")].into_iter()
    }
}

impl Handles for Tokens {
    type Fields = ();

    const FIELDS: () = ();

    fn fields(_source: SourceId) {}
}

/// A token is its own insert shape, without the id: a default of the database
/// makes that.
impl Insertable<Tokens> for Tokens {
    const INSERT_COLUMNS: &'static [&'static str] = &["name"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::Text("a")].into_iter()
    }
}

impl Insertable<Events> for Notes {
    const INSERT_COLUMNS: &'static [&'static str] = &["note"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        std::iter::repeat_n(ValueRef::Text("gift"), self.0)
    }
}

/// An order is written with its lines, so it is no shape.
impl InsertValue<Orders> for Order {
    type Insert = Write<i64, InsertOf<Orders, Self>>;

    type InsertAll = Write<Vec<i64>, InsertOf<Orders, Self>>;

    fn insert(value: &Self) -> Self::Insert {
        insert_nested(value)
    }

    fn insert_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::InsertAll {
        insert_all_nested(values)
    }
}

impl UpdateValue<Orders> for Order {
    type Update = Write<(), UpdateOf<Orders, Self>>;

    fn update(builder: UpdateBuilder<Orders>, value: &Self) -> Self::Update {
        update_nested(builder, value)
    }
}

fn conn(dialect: DialectId) -> Conn {
    Conn::new(dialect)
}

/// Executes `write` in both modes, which must send the same; the result, and
/// what was sent.
fn execute<R: Send, W>(dialect: DialectId, write: impl Fn() -> Write<R, W>) -> (R, Vec<String>) {
    let blocking = conn(dialect);
    let awaited = Held::new(conn(dialect), None);

    let result = write().execute(&blocking).expect("writes");

    now(write().execute(&awaited)).expect("writes");

    assert_eq!(blocking.sent(), awaited.conn.sent(), "both modes agree");

    (result, blocking.sent())
}

/// The error `write` fails with on SQLite, which must have sent nothing.
fn refused<R, W>(write: Write<R, W>) -> ResultError {
    refused_on(DialectId::Sqlite, write)
}

/// The error `write` fails with on `dialect`, which must have sent nothing.
fn refused_on<R, W>(dialect: DialectId, write: Write<R, W>) -> ResultError {
    let conn = conn(dialect);
    let Err(error) = write.execute(&conn) else {
        panic!("expected a refused write");
    };

    assert!(conn.sent().is_empty());

    error.result_error().expect("a result error").clone()
}

#[test]
fn a_shape_gives_a_statement_to_go_on_with() {
    let rows: InsertRows<Orders, Gift> = insert::<Orders>().value(&Gift).value(&Gift);
    let more = insert::<Orders>().values(&[Gift, Gift]).value(&Gift);
    let inferred = insert().value(&Gift);

    assert_eq!(rows.insert.rows.len(), 2);
    assert_eq!(more.insert.rows.len(), 3);
    assert_eq!(inferred.insert.table, Orders::TABLE);
}

/// Inserts any shape, as code did before nested models could be inserted.
fn add<E: Relation + CanInsert, V: Insertable<E>>(shape: &V) -> InsertRows<E, V> {
    insert::<E>().value(shape).value(shape)
}

/// Inserts a model with nested rows of any entity, naming no bound on its id.
fn save<E, M>(model: &M) -> Write<E::Id, InsertOf<E, M>>
where
    E: Entity + CanInsert,
    M: InsertValue<E, Insert = Write<E::Id, InsertOf<E, M>>>,
{
    insert::<E>().value(model)
}

#[test]
fn generic_code_takes_shapes_or_nested_models() {
    let rows = add::<Orders, _>(&Gift);
    let (id, _) = execute(DialectId::Sqlite, || {
        save::<Orders, _>(&order(None, lines(1)))
    });

    assert_eq!(rows.insert.rows.len(), 2);
    assert_eq!(id, 7);
}

#[test]
fn a_nested_model_gives_the_id_of_its_row() {
    let (id, sent) = execute(DialectId::Sqlite, || {
        insert::<Orders>().value(&order(None, lines(1)))
    });

    assert_eq!(id, 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT lines", "COMMIT"]);
}

#[test]
fn nested_models_give_their_ids_in_one_transaction() {
    let orders = [order(None, lines(1)), order(None, lines(0))];

    let (ids, sent) = execute(DialectId::Sqlite, || insert::<Orders>().values(&orders));

    assert_eq!(ids, [7, 7]);
    assert_eq!(
        sent,
        [
            "BEGIN",
            "INSERT orders",
            "INSERT lines",
            "INSERT orders",
            "COMMIT"
        ]
    );
}

#[test]
fn no_nested_models_send_nothing() {
    let none: [Order; 0] = [];

    let (ids, sent) = execute(DialectId::MySql, || insert::<Orders>().values(&none));
    let (count, counted) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&none).affected()
    });

    assert_eq!((ids, count), (Vec::new(), 0));
    assert_eq!((sent, counted), (Vec::new(), Vec::new()));
}

#[test]
fn a_nested_insert_counts_its_own_rows_and_reads_nothing_it_does_not_need() {
    let orders = [order(None, lines(0)), order(None, lines(0))];

    let (count, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&orders).affected()
    });

    assert_eq!(count, 2);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT orders", "COMMIT"]);
}

#[test]
fn a_shape_gives_back_a_generated_id_on_every_dialect() {
    let (id, sent) = execute(DialectId::Sqlite, || {
        insert::<Orders>().value(&Gift).returning_id()
    });

    assert_eq!((id, sent), (7, vec!["INSERT orders".to_owned()]));

    let (id, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().value(&Gift).returning_id()
    });

    assert_eq!(id, 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "SELECT", "COMMIT"]);
}

#[test]
fn a_shape_gives_back_a_supplied_id_without_reading_it() {
    let (id, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().value(&NewOrder(Some(3))).returning_id()
    });

    assert_eq!((id, sent), (3, vec!["INSERT orders".to_owned()]));
}

#[test]
fn mysql_gives_back_the_id_it_generates_for_a_zero() {
    let (id, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().value(&NewOrder(Some(0))).returning_id()
    });

    assert_eq!(id, 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "SELECT", "COMMIT"]);
}

#[test]
fn mysql_refuses_the_id_of_a_generated_key_that_is_no_identity() {
    let id = insert::<Tokens>().value(&Tokens).returning_id();
    let model = insert::<Tokens>().value(&Tokens).returning_model();
    let refusals = [
        refused_on(DialectId::MySql, id),
        refused_on(DialectId::MySql, model),
    ];

    for refusal in refusals {
        assert!(matches!(
            refusal,
            ResultError::Write(WriteError::KeyNotReturned { table }) if table == Tokens::TABLE
        ));
    }
}

#[test]
#[should_panic(expected = "expected a table with a key")]
fn the_id_of_a_row_of_an_entity_without_a_key_is_a_bug() {
    let _ = insert::<Events>().value(&Notes(1)).returning_id();
}

#[test]
#[should_panic(expected = "one value per column of `INSERT_COLUMNS`")]
fn a_shape_with_another_number_of_values_than_columns_is_a_bug() {
    let _ = insert::<Orders>().value(&NewOrder(None)).returning_id();
}

#[test]
#[should_panic(expected = "expected a value for the column `note` to write")]
fn an_update_shape_with_fewer_values_than_columns_is_a_bug() {
    let _ = update::<Orders>().one(&Notes(0));
}

#[test]
#[should_panic(expected = "expected no more values to write than columns")]
fn an_update_shape_with_more_values_than_columns_is_a_bug() {
    let _ = update::<Orders>().apply(&Notes(2));
}

#[test]
#[should_panic(expected = "one value per column of `INSERT_COLUMNS`")]
fn a_row_bound_once_with_fewer_values_than_columns_is_a_bug() {
    let _ = insert_row::<Orders, _>(&Notes(0));
}

#[test]
#[should_panic(expected = "one value per column of `INSERT_COLUMNS`")]
fn a_row_bound_once_with_more_values_than_columns_is_a_bug() {
    let _ = insert_row::<Orders, _>(&Notes(2));
}

#[test]
#[should_panic(expected = "one value per column of `SET_COLUMNS`")]
fn an_update_bound_once_with_fewer_values_than_columns_is_a_bug() {
    let _ = update_row::<Orders, _>(&Notes(0));
}

/// The slot after the assignments is the key's, which an extra value took.
#[test]
#[should_panic(expected = "one value per column of `SET_COLUMNS`")]
fn an_update_bound_once_never_binds_an_extra_value_as_the_key() {
    let row = update_row::<Orders, _>(&Notes(2)).expect("no column is left unchanged");
    let bound = RowRefs::slice(&row).expect("a key");

    assert_eq!(
        bound.get(1),
        Some(&ValueRef::I64(7)),
        "an extra value is bound as the key"
    );
}

#[test]
fn the_id_of_another_number_of_rows_than_one_is_refused() {
    let several = [order(None, lines(1)), order(None, lines(1))];
    let none: [Order; 0] = [];
    let writes = [
        (insert().values(&[Gift, Gift]).returning_id(), 2),
        (insert().values(&[] as &[Gift]).returning_id(), 0),
        (insert().values(&several).returning_id(), 2),
        (insert().values(&none).returning_id(), 0),
    ];

    for (write, expected) in writes {
        assert!(matches!(
            refused(write),
            ResultError::Write(WriteError::NotOneRow { table, rows })
                if table == Orders::TABLE && rows == expected
        ));
    }
}

#[test]
fn an_updated_nested_model_updates_its_row() {
    let ((), sent) = execute(DialectId::Sqlite, || {
        update::<Orders>().one(&order(Some(7), lines(0)))
    });

    assert_eq!(sent, ["UPDATE orders"]);
}

#[test]
fn a_nested_model_without_a_key_is_refused() {
    let write = update::<Orders>().one(&order(None, lines(0)));

    assert!(matches!(
        refused(write),
        ResultError::Write(WriteError::NoKey { table }) if table == Orders::TABLE
    ));
}

#[test]
fn a_nested_model_after_assignments_or_a_filter_is_refused() {
    let edit = order(Some(7), lines(0));
    let writes = [
        update::<Orders>().filter(false).one(&edit),
        update::<Orders>().apply(&Refused).one(&edit),
    ];

    for write in writes {
        assert!(matches!(
            refused(write),
            ResultError::Write(WriteError::Combined { table }) if table == Orders::TABLE
        ));
    }
}

#[test]
fn a_refused_key_keeps_its_error() {
    let write = update::<Orders>()
        .one(&Refused)
        .one(&order(Some(7), lines(0)));

    assert!(matches!(
        refused(write),
        ResultError::Key(KeyError::Missing)
    ));
}
