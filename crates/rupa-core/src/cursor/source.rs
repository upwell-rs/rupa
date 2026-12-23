//! What a cursor reads of a source's table, and whether sort keys hold a
//! unique key of it.

use super::dependence::same;
use crate::column::ColumnMeta;
use crate::entity::{Entity, KeyReference, Relation, UniqueKey};
use crate::ir::TableRef;

/// What a cursor reads of one source's table: its columns and unique
/// keys. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct SourceKeys {
    pub(super) table: TableRef,
    pub(super) columns: &'static [ColumnMeta],
    pub(super) id: &'static [&'static str],
    pub(super) unique: Option<&'static [UniqueKey]>,
    pub(super) references: &'static [KeyReference],
}

impl SourceKeys {
    /// The columns and keys of `R`.
    pub const fn of<R: Relation>() -> Self {
        Self {
            table: R::TABLE,
            columns: R::COLUMNS,
            id: R::ID_COLUMNS,
            unique: R::UNIQUE_KEYS,
            references: R::KEY_REFERENCES,
        }
    }

    /// Whether sort keys `fields`, field names, hold a unique key of the
    /// table.
    pub const fn unique_fields(&self, fields: &[&str]) -> bool {
        unique_order(self.columns, self.id, self.unique, fields, true)
    }
}

/// The rows a `#[query]` cursor page reads, checked at compile time: an
/// entity's sort keys must hold one of its unique keys
/// ([`SourceKeys::unique_fields`]); a model's are checked when the query
/// is built.
/// Generated code's; not public API.
#[doc(hidden)]
pub trait CursorRows {
    /// The entity's keys; `None` for a struct.
    const KEYS: Option<SourceKeys>;
}

impl<E: Entity> CursorRows for E {
    const KEYS: Option<SourceKeys> = Some(SourceKeys::of::<E>());
}

/// Whether sort keys `order` (column names, or field names when `fields`)
/// hold every column of the primary key, or of a unique key whose columns
/// are all `NOT NULL`. Used by generated code at compile time; not public
/// API.
#[doc(hidden)]
pub const fn unique_order(
    columns: &[ColumnMeta],
    id: &[&str],
    unique: Option<&[UniqueKey]>,
    order: &[&str],
    fields: bool,
) -> bool {
    if !id.is_empty() && holds_all(columns, id, order, fields, false) {
        return true;
    }

    let Some(unique) = unique else {
        return false;
    };
    let mut n = 0;

    while n < unique.len() {
        if holds_all(columns, unique[n].columns, order, fields, true) {
            return true;
        }

        n += 1;
    }

    false
}

/// Whether `order` holds every column of `key`, each `NOT NULL` when
/// `not_null`.
const fn holds_all(
    columns: &[ColumnMeta],
    key: &[&str],
    order: &[&str],
    fields: bool,
    not_null: bool,
) -> bool {
    let mut k = 0;

    while k < key.len() {
        let mut found = false;
        let mut o = 0;

        while o < order.len() && !found {
            let mut c = 0;

            while c < columns.len() && !found {
                let meta = &columns[c];
                let named = if fields { meta.field } else { meta.name };

                found = same(named, order[o])
                    && same(meta.name, key[k])
                    && !(not_null && meta.nullable);
                c += 1;
            }

            o += 1;
        }

        if !found {
            return false;
        }

        k += 1;
    }

    true
}
