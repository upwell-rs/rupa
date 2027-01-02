//! What the keys of the children of a `#[loaded]` field say: which children
//! are new, and which rows the lists of a model still hold.

use crate::column::column_named;
use crate::entity::Relation;
use crate::error::{ResultError, WriteError};
use crate::key::{KeyError, KeyWriter};
use crate::model::LoadField;
use crate::value::Value;

use super::KeyedModel;
use super::links::Joined;

/// The columns of a relation, paired: the parent's first.
pub(super) type Pairs = [(&'static str, &'static str)];

/// The stored rows a list holds, as a deletion through another list of the
/// same model needs them: the key of each, one value for each of
/// `id_columns`. Those columns of the key that the parent supplies are in
/// `linked`, with the parent's own, and their values in `keys` say nothing.
/// Generated code's; not public API.
#[derive(Debug)]
#[doc(hidden)]
pub struct Listed {
    pub(super) id_columns: &'static [&'static str],
    pub(super) linked: Vec<(&'static str, &'static str)>,
    pub(super) keys: Vec<Vec<Value>>,
}

impl Listed {
    /// The stored ones of `children`, rows of `E` linked by `pairs`.
    ///
    /// # Errors
    ///
    /// Those of [`key_of`].
    pub(super) fn new<E: Relation, C: KeyedModel<E>>(
        pairs: &Pairs,
        children: &[C],
    ) -> Result<Self, ResultError> {
        let keys = children.iter().filter_map(|child| {
            key_of(pairs, child)
                .map(|key| key.map(KeyWriter::into_values))
                .transpose()
        });
        let is_key = |(_, column): &&(&str, &'static str)| E::ID_COLUMNS.contains(column);

        Ok(Self {
            id_columns: E::ID_COLUMNS,
            linked: pairs.iter().filter(is_key).copied().collect(),
            keys: keys.collect::<Result<_, _>>()?,
        })
    }

    /// The rows of `E` with `keys`, whichever row refers to them.
    pub(super) fn unlinked<E: Relation>(keys: Vec<Vec<Value>>) -> Self {
        Self {
            id_columns: E::ID_COLUMNS,
            linked: Vec::new(),
            keys,
        }
    }

    /// The one row of `E` that the parent refers to by `link`, which gives
    /// its whole key.
    pub(super) fn referred<E: Relation>(link: &Joined) -> Self {
        Self {
            id_columns: E::ID_COLUMNS,
            linked: link
                .iter()
                .map(|&(joined, column)| (column, joined))
                .collect(),
            keys: vec![Vec::new()],
        }
    }

    /// Whether equal values in the key columns that are not linked mean the
    /// same row here and in `other`: the parent supplies the same columns of
    /// both keys with the same values.
    pub(super) fn is_keyed_as(&self, other: &Self) -> bool {
        self.id_columns == other.id_columns
            && self.linked.len() == other.linked.len()
            && self.linked.iter().all(|pair| other.linked.contains(pair))
    }
}

/// The stored rows that the list `children` of `field` holds, for
/// [`delete_children`](super::delete_children) on another list of the model,
/// which holds rows of `D`: none of another table's.
///
/// # Errors
///
/// [`WriteError::NoKey`] for a child without a key that the application has
/// to supply, and [`ResultError::Key`] for a key that identifies no row.
pub fn listed_beside<D, E, P, C>(
    field: &dyn LoadField<P>,
    children: &[C],
) -> Result<Listed, ResultError>
where
    D: Relation,
    E: Relation,
    C: KeyedModel<E>,
{
    match D::TABLE == E::TABLE {
        true => Listed::new(&field.link(), children),
        false => Ok(Listed::unlinked::<E>(Vec::new())),
    }
}

/// `children` with a key, and those that are new.
pub(super) fn by_key<'c, E, C>(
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

/// Whether an unset key can mark a child linked by `pairs` as new.
pub(super) fn keys_mark_new<E: Relation>(pairs: &Pairs) -> bool {
    E::ID_COLUMNS.iter().any(|id| marks_new::<E>(pairs, id))
}

/// The key of `child`, or `None` for a new one.
fn key_of<'c, E, C>(pairs: &Pairs, child: &'c C) -> Result<Option<KeyWriter<'c>>, ResultError>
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

    Ok(Some(key))
}

/// Whether a child without the key column `id` is new: the database
/// generates it, and the parent does not supply it.
fn marks_new<E: Relation>(pairs: &Pairs, id: &str) -> bool {
    let is_generated =
        column_named(E::COLUMNS, id).is_some_and(|column| column.generated.is_some());

    is_generated && pairs.iter().all(|(_, linked)| *linked != id)
}
