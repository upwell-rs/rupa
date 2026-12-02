//! What both `tokio_postgres` drivers' streamed results share beyond the
//! server-side cursor SQL (`rupa_sql::cursor`): how a read row is lent to
//! the decoder.

use std::fmt::Display;

use rupa_core::RowError;

use crate::shared::PgRow;

/// Lends the row `next` read to the decoder through `current`, which
/// keeps it until the next read; a failure becomes the stream's error item.
pub fn lend<E: Display>(
    current: &mut Option<PgRow>,
    next: Option<Result<tokio_postgres::Row, E>>,
) -> Option<Result<&dyn rupa_core::Row, RowError>> {
    match next? {
        Ok(row) => Some(Ok(current.insert(PgRow(row)))),
        Err(error) => Some(Err(RowError::Driver(error.to_string()))),
    }
}
