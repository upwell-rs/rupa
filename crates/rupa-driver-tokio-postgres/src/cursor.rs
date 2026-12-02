//! What both `tokio_postgres` drivers' streamed results share beyond the
//! server-side cursor SQL (`rupa_sql::cursor`): how a read row is lent to
//! the decoder.

use crate::shared::{PgError, PgRow};

/// Lends the row `next` read to the decoder through `current`, which
/// keeps it until the next read. A failure is the stream's error item: the
/// [`PgError`] the buffered path would return.
pub fn lend<E: Into<PgError>>(
    current: &mut Option<PgRow>,
    next: Option<Result<tokio_postgres::Row, E>>,
) -> Option<Result<&dyn rupa_core::Row, PgError>> {
    match next? {
        Ok(row) => Some(Ok(current.insert(PgRow(row)))),
        Err(error) => Some(Err(error.into())),
    }
}
