//! Error types shared by the core and drivers.

mod boxed;
mod conflict;
mod connect;
mod decode;
mod dsl;
mod kind;
mod result;
mod row;
mod shared;
mod source;
#[cfg(test)]
mod tests;
mod tx;
mod write;

pub use boxed::DatabaseError;
pub use conflict::ConflictError;
pub use connect::ConnectError;
pub use decode::{DecodeError, DecodeReason};
pub use dsl::DslError;
pub use kind::{ConflictKind, ConnectionKind, ConstraintKind, ErrorKind, TimeoutKind};
pub use result::ResultError;
pub use row::{RowError, RowSource};
pub use shared::Shared;
pub use source::{Clause, SourceError};
pub use tx::TxError;
pub use write::WriteError;
