//! The rows a deletion must leave alone.

use crate::builder::and_filter;
use crate::ir::ExprNode;
use crate::model::{Key, chunk_len, one_of};
use crate::value::Value;

use super::columns::{all_equal, is_linked, linked, resolve_all};
use super::keys::Link;
use super::op::{Step, resolve};

/// Rows a [`Delete`](super::delete::Delete) leaves alone: those with one of
/// some keys, in the columns that tell them apart, and with the values of
/// `links`, which they share.
#[derive(Debug)]
pub(crate) struct Kept {
    links: Vec<Link>,
    columns: Vec<&'static str>,
    keys: Vec<Key>,
}

impl Kept {
    /// The rows with `keys`, a value for each of `id_columns`, among those
    /// with the values of `links`. The deletion looks at no other rows, so
    /// the columns of `links` are not compared again.
    pub(crate) fn among(
        id_columns: &[&'static str],
        links: &[Link],
        keys: Vec<Vec<Value>>,
    ) -> Self {
        let is_own = |column: &&'static str| !is_linked(links, column);
        let columns: Vec<_> = id_columns.iter().copied().filter(is_own).collect();
        let mut keys: Vec<_> = keys
            .into_iter()
            .map(|key| {
                let own = id_columns.iter().zip(key);

                Key(own
                    .filter(|(column, _)| is_own(column))
                    .map(|(_, value)| value)
                    .collect())
            })
            .collect();

        if columns.is_empty() {
            keys.truncate(1);
        }

        Self {
            links: Vec::new(),
            columns,
            keys,
        }
    }

    /// The rows with `keys`, a value for each of `id_columns`, of which those
    /// of `links` take their values from there.
    pub(crate) fn linked(
        id_columns: &[&'static str],
        links: Vec<Link>,
        keys: Vec<Vec<Value>>,
    ) -> Self {
        let kept = Self::among(id_columns, &links, keys);

        Self { links, ..kept }
    }

    /// Whether it is every row the deletion looks at.
    pub(super) fn is_everything(&self) -> bool {
        self.links.is_empty() && self.columns.is_empty() && !self.keys.is_empty()
    }

    /// Whether there is any such row, after the operations `earlier`: a
    /// `NULL` in a key identifies none.
    pub(super) fn is_any(&self, earlier: &[Step]) -> bool {
        let is_null = |link: &Link| resolve(link.value.clone(), earlier).is_null();

        !self.keys.is_empty() && !self.links.iter().any(is_null)
    }

    /// How many parameters [`condition`](Self::condition) binds for all of
    /// the keys.
    pub(super) fn params(&self) -> usize {
        self.links.len() + self.keys.len() * self.columns.len()
    }

    /// Finds the rows with the first of the keys, which it takes: as many as
    /// a statement can bind beside `bound` other parameters.
    pub(super) fn condition(
        &mut self,
        earlier: &[Step],
        max_params: usize,
        bound: usize,
    ) -> ExprNode {
        let links = resolve_all(linked(&self.links).collect(), earlier);
        let mut found = (!links.is_empty()).then(|| all_equal(links));
        let bound = bound + self.links.len();
        let keys = first(&mut self.keys, max_params, bound, self.columns.len().max(1));

        match self.columns.is_empty() {
            true => drop(keys),
            false => and_filter(&mut found, one_of(&self.columns, keys)),
        }

        found.expect("a deletion with every row kept runs nothing")
    }

    /// Whether [`condition`](Self::condition) took every key.
    pub(super) fn is_taken(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Takes the first of `keys`, as many of `width` values as a statement binds
/// beside `bound` others.
pub(super) fn first(
    keys: &mut Vec<Key>,
    max_params: usize,
    bound: usize,
    width: usize,
) -> impl Iterator<Item = Key> {
    let most = chunk_len(max_params, bound, width).min(keys.len());

    keys.drain(..most)
}
