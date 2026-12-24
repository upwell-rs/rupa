//! Writing the rows of a `#[loaded]` field: what `#[derive(Model)]` calls
//! for one with `insert`, `update` or `delete`, after it added the row that
//! holds the field. Generated code's; not public API.
//!
//! `E` is the children's table and `field` the one of `Part::LOADS` that
//! holds them. A child is new when a key column the database generates is
//! `None`; its linked columns always take the parent's values. Where the
//! application supplies the key, only the database knows whether a child is
//! new, so each is looked for first.
//!
//! The fields of a model are written in this order, so that a freed unique
//! value can be used again, whichever list it is freed from:
//!
//! 1. [`delete_children`], for every field with `delete`. It leaves the rows
//!    alone that another written list of the model holds;
//! 2. for every field, [`update_children`] with `update`,
//!    [`insert_new_children`] with `insert`, or [`save_children`] with both.
//!
//! Under a new parent only [`insert_children`] applies.

use crate::capability::{CanDelete, CanInsert};
use crate::entity::Relation;
use crate::error::ResultError;
use crate::exec::graph::{Graph, Kept, Link, NodeId};
use crate::model::LoadField;

use super::keys::{Listed, Pairs, by_key, keys_mark_new};
use super::{KeyedModel, NestedInsert, NestedUpdate};

/// Inserts every one of `children` under the new row `parent`.
///
/// # Errors
///
/// Why a child can't be written.
pub fn insert_children<E, P, C>(
    graph: &mut Graph,
    parent: NodeId,
    field: &dyn LoadField<P>,
    children: &[C],
) -> Result<(), ResultError>
where
    E: Relation + CanInsert,
    C: NestedInsert<E>,
{
    each_child(graph, parent, &field.link(), children, insert::<E, _>)
}

/// Inserts those of `children` that `parent`, a stored row, does not have
/// yet, and leaves the others alone, with the rows nested in them. A child
/// whose key the database generated is stored already, so `parent` must have
/// it.
///
/// # Errors
///
/// [`WriteError::NotFound`](crate::error::WriteError::NotFound) for a child
/// with such a key that `parent` does not have,
/// [`WriteError::NoKey`](crate::error::WriteError::NoKey) for a child without
/// a key that the application has to supply, and why a child can't be
/// written.
pub fn insert_new_children<E, P, C>(
    graph: &mut Graph,
    parent: NodeId,
    field: &dyn LoadField<P>,
    children: &[C],
) -> Result<(), ResultError>
where
    E: Relation + CanInsert,
    C: NestedInsert<E> + KeyedModel<E>,
{
    let pairs = field.link();
    let (stored, new) = by_key(&pairs, children)?;

    if keys_mark_new::<E>(&pairs) {
        each_child(graph, parent, &pairs, stored, |graph, child, links| {
            check_stored::<E, _>(graph, child, links).map(drop)
        })?;

        return each_child(graph, parent, &pairs, new, insert::<E, _>);
    }

    insert_unmatched::<E, _>(graph, parent, &pairs, &stored, check_stored::<E, C>)
}

/// Updates every one of `children`, which must be stored under `parent`.
///
/// # Errors
///
/// [`WriteError::NoKey`](crate::error::WriteError::NoKey) for a new child,
/// and why a child can't be written.
pub fn update_children<E, P, C>(
    graph: &mut Graph,
    parent: NodeId,
    field: &dyn LoadField<P>,
    children: &[C],
) -> Result<(), ResultError>
where
    E: Relation,
    C: NestedUpdate<E>,
{
    each_child(graph, parent, &field.link(), children, update::<E, _>)
}

/// Updates the stored ones of `children` under `parent`, then inserts the
/// new ones. Nothing marks a child new whose key the application supplies,
/// so it is updated, and inserted when `parent` has no such row.
///
/// # Errors
///
/// [`WriteError::NoKey`](crate::error::WriteError::NoKey) for a child without
/// a key that the application has to supply, and why a child can't be
/// written.
pub fn save_children<E, P, C>(
    graph: &mut Graph,
    parent: NodeId,
    field: &dyn LoadField<P>,
    children: &[C],
) -> Result<(), ResultError>
where
    E: Relation + CanInsert,
    C: NestedInsert<E> + NestedUpdate<E> + KeyedModel<E>,
{
    let pairs = field.link();
    let (stored, new) = by_key(&pairs, children)?;

    if keys_mark_new::<E>(&pairs) {
        each_child(graph, parent, &pairs, stored, update::<E, _>)?;

        return each_child(graph, parent, &pairs, new, insert::<E, _>);
    }

    insert_unmatched::<E, _>(graph, parent, &pairs, &stored, |graph, child, links| {
        child.update_in(graph, links)
    })
}

/// Deletes the rows under `parent` that `field` loads and that are neither
/// among `children` nor in a list of `beside`, the other written lists of
/// the model ([`listed_beside`](super::listed_beside)): such a row moved from
/// one list to another.
///
/// # Errors
///
/// [`WriteError::NoKey`](crate::error::WriteError::NoKey) for a child without
/// a key that the application has to supply, and [`ResultError::Key`] for a
/// key that identifies no row.
pub fn delete_children<E, P, C>(
    graph: &mut Graph,
    parent: NodeId,
    field: &dyn LoadField<P>,
    children: &[C],
    beside: impl IntoIterator<Item = Listed>,
) -> Result<(), ResultError>
where
    E: Relation + CanDelete,
    C: KeyedModel<E>,
{
    let pairs = field.link();
    let mut own = Listed::new(&pairs, children)?;
    let mut kept = Vec::new();

    for other in beside.into_iter().filter(|other| !other.keys.is_empty()) {
        if other.is_keyed_as(&own) {
            own.keys.extend(other.keys);
        } else {
            let links = links(graph, parent, &other.linked);

            kept.push(Kept::linked(other.id_columns, links, other.keys));
        }
    }

    let links = links(graph, parent, &pairs);

    kept.push(Kept::among(own.id_columns, &links, own.keys));
    graph.delete_except::<E>(field.children(), links, kept);

    Ok(())
}

/// Adds each of `children` with `add`, which gets its links to `parent`.
/// Without any, nothing is read of `parent`.
fn each_child<'c, C: 'c>(
    graph: &mut Graph,
    parent: NodeId,
    pairs: &Pairs,
    children: impl IntoIterator<Item = &'c C>,
    add: impl Fn(&mut Graph, &C, &[Link]) -> Result<(), ResultError>,
) -> Result<(), ResultError> {
    let mut children = children.into_iter().peekable();

    if children.peek().is_none() {
        return Ok(());
    }

    let links = links(graph, parent, pairs);

    children.try_for_each(|child| add(graph, child, &links))
}

fn insert<E, C>(graph: &mut Graph, child: &C, links: &[Link]) -> Result<(), ResultError>
where
    E: Relation,
    C: NestedInsert<E>,
{
    graph.insert_child(|graph| child.insert_into(graph, links))
}

fn update<E, C>(graph: &mut Graph, child: &C, links: &[Link]) -> Result<(), ResultError>
where
    E: Relation,
    C: NestedUpdate<E>,
{
    child.update_in(graph, links).map(drop)
}

/// Adds the update that finds `child` among the rows with the values of
/// `links`, and changes nothing.
fn check_stored<E, C>(graph: &mut Graph, child: &C, links: &[Link]) -> Result<NodeId, ResultError>
where
    E: Relation,
    C: KeyedModel<E>,
{
    graph.update::<E>(|key| child.write_key(key), [], links)
}

/// Adds the update `find` makes of each of `children`, then inserts those
/// whose update found no row.
fn insert_unmatched<E, C>(
    graph: &mut Graph,
    parent: NodeId,
    pairs: &Pairs,
    children: &[&C],
    find: impl Fn(&mut Graph, &C, &[Link]) -> Result<NodeId, ResultError>,
) -> Result<(), ResultError>
where
    E: Relation,
    C: NestedInsert<E>,
{
    if children.is_empty() {
        return Ok(());
    }

    let links = links(graph, parent, pairs);
    let found = children
        .iter()
        .map(|child| graph.try_update(|graph| find(graph, child, &links)))
        .collect::<Result<Vec<_>, _>>()?;

    found
        .into_iter()
        .zip(children)
        .try_for_each(|(node, child)| {
            graph.insert_missing(node, |graph| child.insert_into(graph, &links))
        })
}

/// The child's columns of `pairs` with the values `parent` has in its own.
fn links(graph: &mut Graph, parent: NodeId, pairs: &Pairs) -> Vec<Link> {
    pairs
        .iter()
        .map(|(own, column)| Link {
            column,
            value: graph.column(parent, own),
        })
        .collect()
}
