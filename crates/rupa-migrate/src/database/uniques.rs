//! MySQL keeps a unique constraint as a unique index; both the reader and
//! the fold report it as a constraint.

use super::{DatabaseIndex, DatabaseIndexPart, DatabaseTable, DatabaseUnique};

/// Moves every unique index over whole columns to the unique constraints:
/// MySQL makes an index of either and doesn't remember which it was.
pub(crate) fn separate_uniques(tables: &mut [DatabaseTable]) {
    for table in tables {
        for index in std::mem::take(&mut table.indexes) {
            match unique_columns(index) {
                Ok(unique) => table.uniques.push(unique),
                Err(index) => table.indexes.push(index),
            }
        }
    }
}

/// The unique constraint `index` is, or the index back if it isn't one.
fn unique_columns(index: DatabaseIndex) -> Result<DatabaseUnique, DatabaseIndex> {
    let whole = |part: &DatabaseIndexPart| matches!(part, DatabaseIndexPart::Column(_));

    if !index.unique || !index.parts.iter().all(whole) {
        return Err(index);
    }

    let columns = index
        .parts
        .into_iter()
        .filter_map(|part| match part {
            DatabaseIndexPart::Column(column) => Some(column),
            _ => None,
        })
        .collect();

    Ok(DatabaseUnique {
        name: Some(index.name),
        ..DatabaseUnique::new(columns)
    })
}
