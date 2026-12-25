//! Writing the row of an `#[inner_join]` or `#[left_join]` field: what
//! `#[derive(Model)]` calls for one with `insert` or `update`. Generated
//! code's; not public API.
//!
//! `E` is the joined table, and `link` the columns by which the model's own
//! row, the base, refers to the joined one. The base refers to it, so an
//! insert writes the joined row first, and that supplies those columns
//! ([`insert_joined`]).
//!
//! An update writes in this order, so that nothing is added for a base that
//! turns out not to be stored:
//!
//! 1. the base, without those columns;
//! 2. [`insert_new_joined`], for every field with `insert`: only a row whose
//!    generated key is `None` is new;
//! 3. the base again if there was such a row, now referring to it
//!    ([`Graph::refer`]). What it referred to before stays stored;
//! 4. for every field, [`update_joined`] or, without `update`,
//!    [`check_joined`]. Both take a stored row, which has to be the one the
//!    base refers to, and with `insert` only those that are not new
//!    ([`stored_joined`]).

use crate::capability::CanInsert;
use crate::column::column_named;
use crate::entity::Relation;
use crate::error::ResultError;
use crate::exec::graph::{Graph, Input, Link, NodeId};
use crate::key::{KeyError, KeyRefs, key_refs_with};
use crate::value::Value;

use super::keys::Listed;
use super::links::Joined;
use super::{KeyedModel, NestedInsert, NestedUpdate};

/// Inserts `row`, and adds the columns of the new row of `B` that refer to it
/// to `links`: `NULL` without a row.
///
/// # Errors
///
/// Why the row can't be written.
///
/// # Panics
///
/// If `link` names a column that `B` does not have.
pub fn insert_joined<E, B, J>(
    graph: &mut Graph,
    links: &mut Vec<Link>,
    link: &Joined,
    row: Option<&J>,
) -> Result<(), ResultError>
where
    E: Relation + CanInsert,
    B: Relation,
    J: NestedInsert<E>,
{
    let node = row.map(|row| row.insert_into(graph, &[])).transpose()?;

    links.extend(link.iter().map(|&(joined, column)| Link {
        column,
        value: match node {
            Some(node) => graph.column(node, joined),
            None => Input::Value(null::<B>(column)),
        },
    }));

    Ok(())
}

/// Inserts `row` as [`insert_joined`] does, if it is new: its key is not set.
/// Any other row, and none, adds nothing to `links`, so the updated row of `B`
/// keeps the columns that refer to it.
///
/// # Errors
///
/// A key that identifies no row, and why the row can't be written.
///
/// # Panics
///
/// As [`insert_joined`].
pub fn insert_new_joined<E, B, J>(
    graph: &mut Graph,
    links: &mut Vec<Link>,
    link: &Joined,
    row: Option<&J>,
) -> Result<(), ResultError>
where
    E: Relation + CanInsert,
    B: Relation,
    J: NestedInsert<E> + KeyedModel<E>,
{
    match row {
        Some(new) if key_of(new)?.is_none() => insert_joined::<E, B, J>(graph, links, link, row),
        _ => Ok(()),
    }
}

/// `row`, unless [`insert_new_joined`] inserts it.
///
/// # Errors
///
/// [`ResultError::Key`] for a key that identifies no row.
pub fn stored_joined<E, J>(row: Option<&J>) -> Result<Option<&J>, ResultError>
where
    E: Relation,
    J: KeyedModel<E>,
{
    match row {
        Some(new) if key_of(new)?.is_none() => Ok(None),
        _ => Ok(row),
    }
}

/// Updates `row`, to which the updated row `base` must refer. Without a row
/// it changes nothing, whatever `base` refers to.
///
/// # Errors
///
/// A key that identifies no row, and why the row can't be written. The graph
/// fails with [`WriteError::NoKey`](crate::error::WriteError::NoKey) for a
/// row that is not stored yet, and with
/// [`WriteError::NotLinked`](crate::error::WriteError::NotLinked) for one
/// that `base` does not refer to.
pub fn update_joined<E, J>(
    graph: &mut Graph,
    base: NodeId,
    link: &Joined,
    row: Option<&J>,
) -> Result<(), ResultError>
where
    E: Relation,
    J: NestedUpdate<E> + KeyedModel<E>,
{
    let Some(row) = row else {
        return Ok(());
    };

    match require_joined::<E, _>(graph, base, link, row)? {
        Stored::Yes => row.update_in(graph, &[]).map(drop),
        Stored::No => Ok(()),
    }
}

/// Checks that the updated row `base` refers to `row`, which stays as it is:
/// another one would be lost without a trace.
///
/// # Errors
///
/// Those of [`update_joined`].
pub fn check_joined<E, J>(
    graph: &mut Graph,
    base: NodeId,
    link: &Joined,
    row: Option<&J>,
) -> Result<(), ResultError>
where
    E: Relation,
    J: KeyedModel<E>,
{
    match row {
        Some(row) => require_joined::<E, _>(graph, base, link, row).map(drop),
        None => Ok(()),
    }
}

/// The row that a joined field holds, for
/// [`delete_children`](super::delete_children) on a list of the model that
/// holds rows of `D`: none of another table's. One without a key is the row
/// that the same save inserted, to which the model's own row refers by `link`.
///
/// # Errors
///
/// [`ResultError::Key`] for a key that identifies no row.
pub fn joined_beside<D, E, J>(link: &Joined, row: Option<&J>) -> Result<Listed, ResultError>
where
    D: Relation,
    E: Relation,
    J: KeyedModel<E>,
{
    let Some(row) = row.filter(|_| D::TABLE == E::TABLE) else {
        return Ok(Listed::unlinked::<E>(Vec::new()));
    };

    Ok(match key_of(row)? {
        Some(key) => Listed::unlinked::<E>(vec![key]),
        None => Listed::referred::<E>(link),
    })
}

/// Whether a joined row has a key.
enum Stored {
    Yes,
    No,
}

/// Has the graph fail where it comes to `row`, unless `base` refers to it. A
/// declared relation pairs the key's columns in their order.
fn require_joined<E, J>(
    graph: &mut Graph,
    base: NodeId,
    link: &Joined,
    row: &J,
) -> Result<Stored, ResultError>
where
    E: Relation,
    J: KeyedModel<E>,
{
    let Some(key) = key_of(row)? else {
        graph.refuse_unstored::<E>();

        return Ok(Stored::No);
    };
    let pairs = link
        .iter()
        .zip(key)
        .map(|((_, column), value)| (graph.column(base, column), Input::Value(value)))
        .collect();

    graph.require_linked::<E>(pairs);

    Ok(Stored::Yes)
}

/// The key of `row`, or `None` when a part of it is not set.
fn key_of<E, J>(row: &J) -> Result<Option<Vec<Value>>, ResultError>
where
    E: Relation,
    J: KeyedModel<E>,
{
    match key_refs_with(E::ID_COLUMNS.len(), |key| row.write_key(key)) {
        Ok(key) => Ok(Some(KeyRefs::into_owned(key))),
        Err(KeyError::Missing) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// `NULL` for the column `name` of `B`.
fn null<B: Relation>(name: &str) -> Value {
    let column = column_named(B::COLUMNS, name)
        .expect("a declared relation's columns are columns of its tables");

    Value::Null(column.sql_type)
}
