//! Tests of the query builder, the results it decodes and the dialects'
//! capabilities.

#[path = "../fixtures/mod.rs"]
mod fixtures;

mod builder;
mod capabilities;
mod joins;
mod results;
mod ui;
mod update;

use rupa_core::prelude::*;
use rupa_core::query::Output;
use rupa_core::row::ValueRows;
use rupa_core::{ResultError, Value};

fn rows(rows: Vec<Vec<Value>>) -> ValueRows {
    ValueRows::new(rows)
}

fn decode<R: rupa_core::QueryResult>(
    q: &Query<R>,
    mut cursor: ValueRows,
) -> Result<R, ResultError> {
    q.decode(Output::Rows(&mut cursor))
}
