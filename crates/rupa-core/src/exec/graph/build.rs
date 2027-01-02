//! The graphs of whole writes: a [`Graph`] built from models, rows or update
//! shapes, whose own rows are its roots.

use super::keys::NodeId;
use super::row::Row;
use super::state::Graph;
use crate::capability::{Updatable, set_values};
use crate::entity::Relation;
use crate::error::ResultError;
use crate::model::{NestedInsert, NestedUpdate};
use crate::value::Value;

impl Graph {
    /// Inserts `model`, and yields the id of its own row. A model that can't
    /// be written makes a graph that fails before anything is sent.
    ///
    /// # Panics
    ///
    /// If `E`, an entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS).
    pub fn inserting<E: Relation, M: NestedInsert<E> + ?Sized>(model: &M) -> Self {
        let mut graph = Self::inserting_all::<E, M>([model]);

        graph.yield_keys::<E>();

        graph
    }

    /// Inserts every one of `models`, whose own rows are the roots of the
    /// graph, and yields nothing yet. Without a model it runs nothing. A
    /// model that can't be written makes a graph that fails before anything
    /// is sent.
    pub(super) fn inserting_all<'m, E: Relation, M: NestedInsert<E> + ?Sized + 'm>(
        models: impl IntoIterator<Item = &'m M>,
    ) -> Self {
        Self::rooted(models, |graph, model| model.insert_into(graph, &[]))
    }

    /// Inserts each of `rows` into `E`, a value per column, and yields their
    /// ids in that order.
    pub(crate) fn inserting_rows<E: Relation, R>(rows: impl IntoIterator<Item = R>) -> Self
    where
        R: IntoIterator<Item = (&'static str, Value)>,
    {
        let mut graph = Self::rooted(rows, |graph, values| {
            Ok(graph.push(Row::insert_owned::<E>(values)))
        });

        graph.yield_keys::<E>();

        graph
    }

    /// Updates `model`, whose own row is the root of the graph, and yields
    /// nothing. A model that can't be written makes a graph that fails before
    /// anything is sent.
    pub fn updating<E: Relation, M: NestedUpdate<E> + ?Sized>(model: &M) -> Self {
        Self::updating_all::<E, M>([model])
    }

    /// Updates every one of `models`, as [`updating`](Self::updating) does
    /// one. Without a model it runs nothing.
    pub(super) fn updating_all<'m, E: Relation, M: NestedUpdate<E> + ?Sized + 'm>(
        models: impl IntoIterator<Item = &'m M>,
    ) -> Self {
        Self::rooted(models, |graph, model| model.update_in(graph, &[]))
    }

    /// Updates the row that each of `shapes` identifies, if it exists. They
    /// are the roots of the graph.
    pub(super) fn updating_shapes<'v, E: Relation, V: Updatable<E> + 'v>(
        shapes: impl IntoIterator<Item = &'v V>,
    ) -> Self {
        Self::rooted(shapes, |graph, shape| {
            let set = set_values::<E, V>(shape);

            graph.try_update(|graph| graph.update::<E>(|key| shape.write_key(key), set, &[]))
        })
    }

    /// The graph whose roots are the rows that `add` adds for each of
    /// `values`, or one that only fails with the first error of `add`.
    fn rooted<T>(
        values: impl IntoIterator<Item = T>,
        add: impl Fn(&mut Self, T) -> Result<NodeId, ResultError>,
    ) -> Self {
        let mut graph = Self::default();

        graph.failed = values
            .into_iter()
            .try_for_each(|value| {
                let node = add(&mut graph, value)?;

                graph.roots.push(node);

                Ok(())
            })
            .err();

        graph
    }
}
