//! Tests of `insert::<E>().model(..)` and `update::<E>().model(..)`: what
//! they run, and what they refuse before anything is sent.

use super::{insert, update};
use crate::capability::{CanInsert, Keyed, Updatable};
use crate::dialect::DialectId;
use crate::entity::{Entity, FromRow, Relation};
use crate::error::{ResultError, WriteError};
use crate::exec::graph::tests::{Conn, Order, Orders, order};
use crate::exec::{ExecError, Execute, Write};
use crate::key::{KeyError, KeyWriter};
use crate::model::InsertModel;
use crate::row::Row;
use crate::value::{Value, ValueRef};

impl CanInsert for Orders {}

impl FromRow for Orders {
    fn from_row(_row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Self)
    }
}

impl Entity for Orders {
    type Id = i64;
    type IdRef<'a> = &'a i64;

    fn id(&self) -> &i64 {
        &0
    }

    fn to_values(&self) -> Vec<Value> {
        Vec::new()
    }
}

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

fn sqlite() -> Conn {
    Conn::new(DialectId::Sqlite)
}

fn model(id: Option<i64>) -> Order {
    order(id, Vec::new())
}

/// The error `write` fails with, which must have sent nothing.
fn refused(write: Write<()>) -> ResultError {
    let conn = sqlite();
    let error = write.execute(&conn).expect_err("refused");

    assert!(conn.sent().is_empty());

    error.result_error().expect("a result error").clone()
}

#[test]
fn an_inserted_model_gives_the_id_of_its_row() {
    let conn = sqlite();

    let id = insert::<Orders>().model(&model(None)).execute(&conn);

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(conn.sent(), ["INSERT orders"]);
}

/// Inserts a model of any entity, naming no bound on its id.
fn save<E: Entity + CanInsert, M: InsertModel<E>>(model: &M) -> Write<E::Id> {
    insert::<E>().model(model)
}

#[test]
fn code_generic_over_the_entity_inserts_a_model() {
    let conn = sqlite();

    let id = save::<Orders, _>(&model(None)).execute(&conn);

    assert_eq!(id.expect("inserts"), 7);
}

#[test]
fn an_updated_model_updates_its_row() {
    let conn = sqlite();

    let updated = update::<Orders>().model(&model(Some(7))).execute(&conn);

    updated.expect("updates");
    assert_eq!(conn.sent(), ["UPDATE orders"]);
}

#[test]
fn a_model_without_a_key_is_refused() {
    let write = update::<Orders>().model(&model(None));

    assert!(matches!(
        refused(write),
        ResultError::Write(WriteError::NoKey { table }) if table == Orders::TABLE
    ));
}

#[test]
fn a_model_after_assignments_or_a_filter_is_refused() {
    let edit = model(Some(7));
    let writes = [
        update::<Orders>().filter(false).model(&edit),
        update::<Orders>().apply(&Refused).model(&edit),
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
    let write = update::<Orders>().one(&Refused).model(&model(Some(7)));

    assert!(matches!(
        refused(write),
        ResultError::Key(KeyError::Missing)
    ));
}
