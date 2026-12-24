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

/// A country of either write, its code a type of the caller's choice.
#[derive(Model)]
#[model(entity = Country, insert, update)]
struct CountryEdit<C> {
    #[id]
    code: C,
    name: String,
}

/// A country that is only updated, so it may lack its code.
#[derive(Model)]
#[model(entity = Country, update)]
struct Rename {
    #[id]
    code: Option<String>,
    name: String,
}

/// `Country`, under another name.
type Land = Country;

/// A line read with the line its order id names, a self join, and with a
/// country found through an alias of its type: columns that are only read.
#[derive(Model)]
#[model(
    entity = Line,
    left_join = Line as twin on twin::id == order_id,
    inner_join = Country on Country::code == sku,
    insert,
    update
)]
struct JoinedLine<S> {
    #[id]
    id: Option<i64>,
    #[from(Line::order_id, source = 0)]
    order: i64,
    sku: S,
    #[from(Line::sku, source = 1)]
    _twin_sku: Option<String>,
    #[from(twin::order_id)]
    _twin_order: Option<i64>,
    #[from(Land::name)]
    _land: String,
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
fn a_key_the_application_supplies_is_inserted() {
    let sweden = CountryEdit {
        code: String::from("se"),
        name: "Sweden".into(),
    };

    let values = Insertable::<Country>::insert_values(&sweden).map(ValueRef::into_value);

    assert_eq!(values.collect::<Vec<_>>(), [text("se"), text("Sweden")]);
}

#[test]
fn a_key_that_may_be_unset_is_no_insert_shape_unless_generated() {
    const { assert!(Inserts::<LineEdit, Line>::ANSWER) };
    const { assert!(Inserts::<CountryEdit<String>, Country>::ANSWER) };
    const { assert!(!Inserts::<CountryEdit<Option<String>>, Country>::ANSWER) };
}

#[test]
fn an_update_takes_a_key_that_may_be_unset() {
    let rename = |code: Option<&str>| Rename {
        code: code.map(Into::into),
        name: "Sweden".into(),
    };
    let edit = CountryEdit {
        code: Some(String::from("se")),
        name: "Sweden".into(),
    };
    let (stored, unset) = (rename(Some("se")), rename(None));

    for key in [
        shape_key::<Country, _>(&stored),
        shape_key::<Country, _>(&edit),
    ] {
        let key = key.expect("a key");

        assert!(matches!(key.as_slice(), [ValueRef::Text("se")]));
    }

    assert!(matches!(
        shape_key::<Country, _>(&unset),
        Err(KeyError::Missing)
    ));
}

#[test]
fn a_model_written_under_a_parent_is_no_insert_shape() {
    let columns = <ChildLine as Updatable<Line>>::SET_COLUMNS;

    assert_eq!(columns, ["stock_unit"]);
    const { assert!(Inserts::<LineEdit, Line>::ANSWER) };
    const { assert!(!Inserts::<ChildLine, Line>::ANSWER) };
    const { assert!(!Inserts::<ReadLine, Line>::ANSWER) };
}

#[test]
fn columns_of_joined_tables_are_only_read() {
    let line = JoinedLine {
        id: None,
        order: 3,
        sku: String::from("bolt"),
        _twin_sku: Some("nut".into()),
        _twin_order: Some(4),
        _land: "Sweden".into(),
    };

    let values = Insertable::<Line>::insert_values(&line).map(ValueRef::into_value);

    let inserted = <JoinedLine<String> as Insertable<Line>>::INSERT_COLUMNS;
    let set = <JoinedLine<String> as Updatable<Line>>::SET_COLUMNS;
    assert_eq!(inserted, ["order_id", "stock_unit"]);
    assert_eq!(set, ["order_id", "stock_unit"]);
    assert_eq!(values.collect::<Vec<_>>(), [Value::I64(3), text("bolt")]);
}
