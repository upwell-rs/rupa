//! Writing the rows of a `#[loaded]` field: what `#[derive(Model)]` calls
//! for one with `insert`, `update` or `delete`, after it added the row that
//! holds the field. Generated code's; not public API.
//!
//! `E` is the children's table and `field` the one of `Part::LOADS` that
//! holds them. A child is new when a key column the database generates is
//! `None`; its linked columns always take the parent's values.
//!
//! A field is written in this order, so that a freed unique value can be
//! used again:
//!
//! 1. [`delete_children`], for `delete`;
//! 2. [`update_children`], then [`insert_new_children`]; for both `insert`
//!    and `update`, [`save_children`] instead.
//!
//! Under a new parent only [`insert_children`] applies.

use crate::capability::{CanDelete, CanInsert};
use crate::entity::Relation;
use crate::error::{ResultError, WriteError};
use crate::exec::graph::{Graph, Link, NodeId};
use crate::key::{KeyError, KeyWriter};
use crate::model::LoadField;
use crate::value::Value;

use super::{KeyedModel, NestedInsert, NestedUpdate};

/// The columns of a relation, paired: the parent's first.
type Pairs = [(&'static str, &'static str)];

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
    insert_all(graph, parent, &field.link(), children)
}

/// Inserts those of `children` that are new under the stored row `parent`,
/// and leaves the others alone.
///
/// # Errors
///
/// [`WriteError::NoKey`] for a child without a key that the application has
/// to supply, and why a child can't be written.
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
    let (_, new) = by_key(&pairs, children)?;

    insert_all(graph, parent, &pairs, new)
}

/// Updates every one of `children`, which must be stored under `parent`.
///
/// # Errors
///
/// [`WriteError::NoKey`] for a new child, and why a child can't be written.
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
    update_all(graph, parent, &field.link(), children)
}

/// Updates the stored ones of `children` under `parent`, then inserts the
/// new ones. Nothing marks a child new whose key the application supplies,
/// so it is updated, and inserted when `parent` has no such row.
///
/// # Errors
///
/// [`WriteError::NoKey`] for a child without a key that the application has
/// to supply, and why a child can't be written.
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

    if E::ID_COLUMNS.iter().any(|id| marks_new::<E>(&pairs, id)) {
        update_all(graph, parent, &pairs, stored)?;

        return insert_all(graph, parent, &pairs, new);
    }

    if children.is_empty() {
        return Ok(());
    }

    let links = links(graph, parent, &pairs);
    let updates = children
        .iter()
        .map(|child| graph.try_update(|graph| child.update_in(graph, &links)))
        .collect::<Result<Vec<_>, _>>()?;

    updates
        .into_iter()
        .zip(children)
        .try_for_each(|(update, child)| {
            graph.insert_missing(update, |graph| child.insert_into(graph, &links))
        })
}

/// Deletes the rows under `parent` that `field` loads and that are not among
/// `children`: all of them when there are none.
///
/// # Errors
///
/// [`WriteError::NoKey`] for a child without a key that the application has
/// to supply, and [`ResultError::Key`] for a key that identifies no row.
pub fn delete_children<E, P, C>(
    graph: &mut Graph,
    parent: NodeId,
    field: &dyn LoadField<P>,
    children: &[C],
) -> Result<(), ResultError>
where
    E: Relation + CanDelete,
    C: KeyedModel<E>,
{
    let pairs = field.link();
    let kept = children
        .iter()
        .filter_map(|child| key_of(&pairs, child).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let links = links(graph, parent, &pairs);

    graph.delete_except::<E>(field.children(), links, kept);

    Ok(())
}

fn insert_all<'c, E, C>(
    graph: &mut Graph,
    parent: NodeId,
    pairs: &Pairs,
    children: impl IntoIterator<Item = &'c C>,
) -> Result<(), ResultError>
where
    E: Relation,
    C: NestedInsert<E> + 'c,
{
    let mut children = children.into_iter().peekable();

    if children.peek().is_none() {
        return Ok(());
    }

    let links = links(graph, parent, pairs);

    children.try_for_each(|child| graph.insert_child(|graph| child.insert_into(graph, &links)))
}

fn update_all<'c, E, C>(
    graph: &mut Graph,
    parent: NodeId,
    pairs: &Pairs,
    children: impl IntoIterator<Item = &'c C>,
) -> Result<(), ResultError>
where
    E: Relation,
    C: NestedUpdate<E> + 'c,
{
    let mut children = children.into_iter().peekable();

    if children.peek().is_none() {
        return Ok(());
    }

    let links = links(graph, parent, pairs);

    children.try_for_each(|child| child.update_in(graph, &links).map(drop))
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

/// `children` with a key, and those that are new.
fn by_key<'c, E, C>(
    pairs: &Pairs,
    children: &'c [C],
) -> Result<(Vec<&'c C>, Vec<&'c C>), ResultError>
where
    E: Relation,
    C: KeyedModel<E>,
{
    let mut stored = Vec::new();
    let mut new = Vec::new();

    for child in children {
        match key_of(pairs, child)? {
            Some(_) => stored.push(child),
            None => new.push(child),
        }
    }

    Ok((stored, new))
}

/// The key of `child`, or `None` for a new one.
fn key_of<E, C>(pairs: &Pairs, child: &C) -> Result<Option<Vec<Value>>, ResultError>
where
    E: Relation,
    C: KeyedModel<E>,
{
    let mut key = KeyWriter::new();

    match child.write_key(&mut key) {
        Ok(()) => {}
        Err(KeyError::Missing) => {
            let missing = E::ID_COLUMNS.get(key.len());

            return match missing.is_some_and(|id| marks_new::<E>(pairs, id)) {
                true => Ok(None),
                false => Err(WriteError::NoKey { table: E::TABLE }.into()),
            };
        }
        Err(error) => return Err(error.into()),
    }

    if key.len() != E::ID_COLUMNS.len() {
        return Err(KeyError::Arity {
            expected: E::ID_COLUMNS.len(),
            found: key.len(),
        }
        .into());
    }

    Ok(Some(key.into_values()))
}

/// Whether a child without the key column `id` is new: the database
/// generates it, and the parent does not supply it.
fn marks_new<E: Relation>(pairs: &Pairs, id: &str) -> bool {
    let is_generated = E::COLUMNS
        .iter()
        .any(|column| column.name == id && column.generated.is_some());

    is_generated && pairs.iter().all(|(_, linked)| *linked != id)
}
