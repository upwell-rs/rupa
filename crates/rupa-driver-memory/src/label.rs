//! The order of two labels of one enum, as the engines that store it sort
//! them.

use std::cmp::Ordering;

use rupa_core::custom::EnumLabel;

#[cfg(test)]
mod tests;

/// How `x` and `y`, labels of the same enum, order: by declaration for a
/// named type, as PostgreSQL's enum types sort, and by text for one without
/// a name, which PostgreSQL and SQLite store as text.
pub(crate) fn labels(x: EnumLabel, y: EnumLabel) -> Ordering {
    match x.ty().name {
        Some(_) => x.position().cmp(&y.position()),
        None => x.as_str().cmp(y.as_str()),
    }
}
