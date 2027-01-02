//! A consignment and the items in it: a table with a generated key and a default,
//! rows below it, and a model written by hand that writes both.

use rupa::core::ResultError;
use rupa::core::builder::{insert_all_nested, insert_nested, update_all_nested, update_nested};
use rupa::core::exec::graph::{Graph, Link, NodeId};
use rupa::core::key::{IdArg, KeyError};
use rupa::core::model::{NestedInsert, NestedUpdate};
use rupa::core::prepared::Bind;
use rupa::prelude::*;
use rupa::{InsertOf, InsertValue, Many, UpdateOf, UpdateValue, Write};

/// A consignment, whose revision is a default of the database.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "consignments", schema = "conformance", get, insert)]
pub struct Consignment {
    #[id(generated)]
    pub id: i64,
    pub label: String,
    #[column(generated)]
    pub revision: i32,
}

/// An item of a consignment, numbered within it.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "consignment_items", schema = "conformance", insert)]
pub struct ConsignmentItem {
    #[id]
    #[column(references = Consignment)]
    pub consignment_id: i64,
    #[id]
    pub number: i64,
    pub name: String,
}

/// Insert input for a [`Consignment`] alone.
#[derive(Debug, Clone, Insertable)]
#[insertable(entity = Consignment)]
pub struct NewConsignment {
    pub label: String,
}

/// A consignment with its items, each written with it. An insert supplies the
/// id if there is one; an update inserts the items.
#[derive(Debug, Clone)]
pub struct PackedConsignment {
    pub id: Option<i64>,
    pub label: &'static str,
    pub items: Vec<&'static str>,
}

impl PackedConsignment {
    /// A consignment that is not stored yet, with `items`.
    pub fn new(label: &'static str, items: &[&'static str]) -> Self {
        Self {
            id: None,
            label,
            items: items.to_vec(),
        }
    }

    fn pack(&self, graph: &mut Graph, consignment: NodeId) {
        for (number, name) in (1_i64..).zip(&self.items) {
            let link = Link {
                column: "consignment_id",
                value: graph.column(consignment, "id"),
            };

            graph.insert::<ConsignmentItem>(
                [("number", number.bind()), ("name", name.bind())],
                &[link],
            );
        }
    }
}

impl NestedInsert<Consignment> for PackedConsignment {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let id = self.id.as_ref().map(|id| ("id", id.bind()));
        let label = ("label", self.label.bind());
        let consignment = graph.insert::<Consignment>(id.into_iter().chain([label]), links);

        self.pack(graph, consignment);

        Ok(consignment)
    }
}

impl NestedUpdate<Consignment> for PackedConsignment {
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let consignment = graph.update::<Consignment>(
            |key| self.id.as_ref().ok_or(KeyError::Missing)?.write_key(key),
            [("label", self.label.bind())],
            links,
        )?;

        self.pack(graph, consignment);

        Ok(consignment)
    }
}

impl InsertValue<Consignment> for PackedConsignment {
    type Insert = Write<i64, InsertOf<Consignment, Self>>;

    type InsertAll = Write<Vec<i64>, InsertOf<Consignment, Self, Many>>;

    fn insert(value: &Self) -> Self::Insert {
        insert_nested(value)
    }

    fn insert_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::InsertAll {
        insert_all_nested(values)
    }
}

impl UpdateValue<Consignment> for PackedConsignment {
    type Update = Write<(), UpdateOf<Consignment, Self>>;

    type UpdateAll = Write<(), UpdateOf<Consignment, Self, Many>>;

    fn update(value: &Self) -> Self::Update {
        update_nested(value)
    }

    fn update_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::UpdateAll {
        update_all_nested(values)
    }
}
