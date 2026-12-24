//! The models and helpers the `model_writes` tests share.

use std::marker::PhantomData;

use rupa::Insertable;
use rupa::core::Value;
use rupa::prelude::*;

/// A line of an order: a generated key, a renamed column and a column the
/// database fills in.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "lines", insert)]
pub struct Line {
    #[id(generated)]
    pub id: i64,
    pub order_id: i64,
    #[column(name = "stock_unit")]
    pub sku: String,
    pub r#type: Option<String>,
    #[column(generated)]
    pub added: i64,
}

/// Every column of a line, generated ones in the middle and at the end.
#[derive(Model)]
#[model(entity = Line, insert, update)]
pub struct LineEdit {
    pub order_id: i64,
    #[id]
    pub id: Option<i64>,
    pub sku: String,
    pub r#type: Option<String>,
    pub added: i64,
}

/// A line that is only written under its order: an update shape and no
/// insert shape.
#[derive(Model)]
#[model(entity = Line, insert(parent = order_id), update)]
pub struct ChildLine {
    #[id]
    pub id: Option<i64>,
    pub sku: String,
}

/// A country, keyed by a code the application supplies.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "countries", insert)]
pub struct Country {
    #[id]
    pub code: String,
    pub name: String,
}

/// A country of either write, its code a type of the caller's choice.
#[derive(Model)]
#[model(entity = Country, insert, update)]
pub struct CountryEdit<C> {
    #[id]
    pub code: C,
    pub name: String,
}

/// The answer of the type-level questions the tests ask, for a type that does
/// not have what is asked for: an inherent constant of the same name wins
/// where it does.
pub trait Otherwise {
    const ANSWER: bool = false;
}

/// Whether `T` is an insert shape of `E`: the inherent constant when it is,
/// and otherwise that of [`Otherwise`].
pub struct Inserts<T, E>(PhantomData<(T, E)>);

impl<T, E> Otherwise for Inserts<T, E> {}

impl<E: Relation, T: Insertable<E>> Inserts<T, E> {
    pub const ANSWER: bool = true;
}

pub fn line() -> LineEdit {
    LineEdit {
        order_id: 3,
        id: Some(5),
        sku: "bolt".into(),
        r#type: None,
        added: 9,
    }
}

pub fn text(value: &str) -> Value {
    Value::Text(value.into())
}
