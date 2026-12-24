//! What the keys of the children of a `#[loaded]` field say: which children
//! are new.

use crate::column::column_named;
use crate::entity::Relation;
use crate::error::{ResultError, WriteError};
use crate::key::{KeyError, KeyWriter};

use super::KeyedModel;

/// The columns of a relation, paired: the parent's first.
pub(super) type Pairs = [(&'static str, &'static str)];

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
pub(super) fn key_of<'c, E, C>(
    pairs: &Pairs,
    child: &'c C,
) -> Result<Option<KeyWriter<'c>>, ResultError>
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
