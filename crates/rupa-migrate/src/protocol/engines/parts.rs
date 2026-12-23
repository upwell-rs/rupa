//! The rows that tell how far a migration in parts got.

use rupa_core::dialect::DialectId;
use rupa_core::{SqlType, Value};

use super::covered_row;
use crate::{CatalogEntry, Covered};

/// Column types of the unfinished migration's row: its newest attempt,
/// version, checksum and committed parts.
pub const UNFINISHED_COLUMNS: [SqlType; 4] =
    [SqlType::I64, SqlType::Text, SqlType::Bytes, SqlType::I64];

/// The parameters that record a committed part of `entry` by `attempt`:
/// version, checksum on `dialect`, attempt.
pub fn part_row(entry: &CatalogEntry, attempt: i64, dialect: DialectId) -> [Value; 3] {
    let part = Covered {
        version: entry.version,
        checksum: entry.checksum_for(dialect),
    };

    covered_row(&part, attempt)
}
