//! What a model with `insert` and `update` writes: the columns it names and
//! the values it lends. `rupa-driver-rusqlite`'s `model_writes` test runs
//! such models on SQLite.

use rupa::KeyError;
use rupa::core::capability::shape_key;
use rupa::core::{SqlType, Value, ValueRef};
use rupa::prelude::*;

/// A line of an order: a generated key, a renamed column and a column the
/// database fills in.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "lines", insert)]
struct Line {
    #[id(generated)]
    id: i64,
    order_id: i64,
    #[column(name = "stock_unit")]
    sku: String,
    r#type: Option<String>,
    #[column(generated)]
    added: i64,
}

/// Every column of a line, generated ones in the middle and at the end.
#[derive(Model)]
#[model(entity = Line, insert, update)]
struct LineEdit {
    order_id: i64,
    #[id]
    id: Option<i64>,
    sku: String,
    r#type: Option<String>,
    added: i64,
}

/// A line that is only written under its order: an update shape and no
/// insert shape.
#[derive(Model)]
#[model(entity = Line, insert(parent = order_id), update)]
struct ChildLine {
    #[id]
    id: Option<i64>,
    sku: String,
}

/// A line that is read, its key marked.
#[derive(Model)]
#[model(entity = Line)]
#[expect(dead_code, reason = "only its impls are looked at")]
struct ReadLine {
    #[id]
    id: i64,
    sku: String,
}

/// A country, keyed by a code the application supplies.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "countries", insert)]
struct Country {
    #[id]
    code: String,
    name: String,
}

/// A country that may lack its code.
#[derive(Model)]
#[model(entity = Country, insert)]
struct NewCountry {
    #[id]
    code: Option<String>,
    name: String,
}

/// Whether `T` is an insert shape of `E`: the inherent constant when it is,
/// and otherwise that of [`NoShape`].
struct Inserts<T, E>(std::marker::PhantomData<(T, E)>);

/// The answer of [`Inserts`] for a type that is no insert shape.
trait NoShape {
    const ANSWER: bool = false;
}

impl<T, E> NoShape for Inserts<T, E> {}

impl<E: Relation, T: Insertable<E>> Inserts<T, E> {
    const ANSWER: bool = true;
}

fn line() -> LineEdit {
    LineEdit {
        order_id: 3,
        id: Some(5),
        sku: "bolt".into(),
        r#type: None,
        added: 9,
    }
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

#[test]
fn an_insert_writes_every_column_but_generated_ones() {
    let line = line();

    let values = Insertable::<Line>::insert_values(&line);

    let columns = <LineEdit as Insertable<Line>>::INSERT_COLUMNS;
    assert_eq!(columns, ["order_id", "stock_unit", "type"]);
    assert_eq!(values.size_hint(), (3, Some(3)));
    assert_eq!(
        values.map(ValueRef::into_value).collect::<Vec<_>>(),
        [Value::I64(3), text("bolt"), Value::Null(SqlType::Text)]
    );
}

#[test]
fn an_update_sets_every_column_but_the_key_and_generated_ones() {
    let line = line();

    let values = Updatable::<Line>::update_values(&line);

    let columns = <LineEdit as Updatable<Line>>::SET_COLUMNS;
    let key = shape_key::<Line, _>(&line).expect("a key");
    assert_eq!(columns, ["order_id", "stock_unit", "type"]);
    assert_eq!(
        values
            .map(|value| value.map(ValueRef::into_value))
            .collect::<Vec<_>>(),
        [
            Some(Value::I64(3)),
            Some(text("bolt")),
            Some(Value::Null(SqlType::Text))
        ]
    );
    assert!(matches!(key.as_slice(), [ValueRef::I64(5)]));
}

#[test]
fn text_is_lent_from_the_model() {
    let line = line();

    let sku = Insertable::<Line>::insert_values(&line).nth(1);

    let Some(ValueRef::Text(sku)) = sku else {
        panic!("borrowed text");
    };
    assert_eq!(sku.as_ptr(), line.sku.as_ptr());
}

#[test]
fn a_key_that_is_none_names_no_row() {
    let new = LineEdit { id: None, ..line() };

    let key = shape_key::<Line, _>(&new);

    assert!(matches!(key, Err(KeyError::Missing)));
}

#[test]
fn an_unset_key_the_application_supplies_is_inserted_as_null() {
    let country = |code: Option<&str>| NewCountry {
        code: code.map(Into::into),
        name: "Sweden".into(),
    };
    let values = |country: &NewCountry| -> Vec<_> {
        Insertable::<Country>::insert_values(country)
            .map(ValueRef::into_value)
            .collect()
    };

    let given = values(&country(Some("se")));
    let unset = values(&country(None));

    assert_eq!(given, [text("se"), text("Sweden")]);
    assert_eq!(unset, [Value::Null(SqlType::Text), text("Sweden")]);
}

#[test]
fn a_model_written_under_a_parent_is_no_insert_shape() {
    let columns = <ChildLine as Updatable<Line>>::SET_COLUMNS;

    assert_eq!(columns, ["stock_unit"]);
    const { assert!(Inserts::<LineEdit, Line>::ANSWER) };
    const { assert!(!Inserts::<ChildLine, Line>::ANSWER) };
    const { assert!(!Inserts::<ReadLine, Line>::ANSWER) };
}
