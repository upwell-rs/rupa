//! The compile-time entry point of the cursor check, for `#[query]`.

use super::declared::GroupKey;
use super::fixed::{Fixed, FixedColumn};
use super::shape::JoinShape;
use crate::cursor::SourceKeys;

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

/// Whether sort keys `keys` tell any two joined rows apart, over
/// `sources` joined by `joins`, or compile time cannot tell: they fix
/// every source. `rows` holds a slot per source and `pins`
/// [`fixed_width`] of them. Used by generated code at compile time; not
/// public API.
#[doc(hidden)]
pub const fn cursor_unique<'a>(
    sources: &'a [SourceKeys],
    joins: &'a [JoinShape<'a>],
    keys: &[GroupKey<'a>],
    rows: &mut [bool],
    pins: &mut [FixedColumn<'a>],
) -> bool {
    let mut fixed = Fixed::new(sources, joins, rows, pins);
    let mut k = 0;

    while k < keys.len() {
        if let Some(column) = keys[k].column() {
            fixed.seed(column);
        }

        k += 1;
    }

    fixed.settle();

    if !fixed.complete() {
        return true;
    }

    fixed.every_source()
}
