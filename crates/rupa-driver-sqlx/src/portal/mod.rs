//! Streamed results on [`SqlxExecutor`](crate::SqlxExecutor): its async
//! `Portal` and cursor, and opening what the cursor reads.

mod cursor;
mod open;

pub use cursor::SqlxCursor;
