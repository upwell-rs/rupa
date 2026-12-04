//! The compile-time entry point of the cursor check, for `#[query]`.

use super::declared::{GroupField, GroupKey};
use super::fixed::{Fixed, FixedColumn};
use super::shape::JoinShape;
use crate::cursor::SourceKeys;

/// The rows of a cursor page as `#[query]` checks them at compile time.
/// Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum RowKind {
    /// Rows compile time knows nothing of: checked when the query is built.
    Unknown,
    /// A row of every source: a `#[derive(Joined)]` struct, or a tuple.
    Sources,
    /// One row per group: a `#[derive(Aggregate)]` struct's fields.
    Groups(&'static [GroupField]),
}

/// How many fixed columns [`cursor_unique`] may record: one per sort key,
/// and two per equality of `joins`.
pub const fn fixed_width(joins: &[JoinShape<'_>], keys: usize) -> usize {
    let mut width = keys;
    let mut j = 0;

    while j < joins.len() {
        let mut i = 0;

        while joins[j].equality(i).is_some() {
            i += 1;
        }

        width += 2 * i;
        j += 1;
    }

    width
}

/// Whether sort keys `keys` tell any two rows of `kind` apart, over
/// `sources` joined by `joins`, or compile time cannot tell: they fix
/// every source, or, over groups, every grouping key. `rows` holds a slot
/// per source and `pins` [`fixed_width`] of them. Used by generated code
/// at compile time; not public API.
#[doc(hidden)]
pub const fn cursor_unique<'a>(
    sources: &'a [SourceKeys],
    joins: &'a [JoinShape<'a>],
    kind: RowKind,
    keys: &[GroupKey<'a>],
    rows: &mut [bool],
    pins: &mut [FixedColumn<'a>],
) -> bool {
    let fields = match kind {
        RowKind::Unknown => return true,
        RowKind::Sources => &[],
        RowKind::Groups(fields) => fields,
    };
    let mut fixed = Fixed::new(sources, joins, rows, pins);
    let mut k = 0;

    while k < keys.len() {
        match keys[k].column(sources, fields) {
            Ok(Some(column)) => fixed.seed(column),
            Ok(None) => {}
            Err(()) => return true,
        }

        k += 1;
    }

    fixed.settle();

    if !fixed.complete() {
        return true;
    }

    if matches!(kind, RowKind::Sources) {
        return fixed.every_source();
    }

    let mut f = 0;

    while f < fields.len() {
        if fields[f].is_key() {
            match fields[f].source_column(sources) {
                Ok(Some(column)) if fixed.column(&column) => {}
                Ok(_) => return false,
                Err(()) => return true,
            }
        }

        f += 1;
    }

    true
}
