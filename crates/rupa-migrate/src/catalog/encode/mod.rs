//! Canonical checksum records for schema operations.
//!
//! Part of [`CHECKSUM_FORMAT`](super::CHECKSUM_FORMAT): every field is a
//! length-prefixed record in a fixed order, behind a tag naming its variant.
//! Changing any encoding changes applied checksums. From the first release
//! on, that requires a new format identity; before it, the change must be
//! declared as breaking in its commit. The exhaustive matches make every new
//! IR variant decide its encoding.

mod comments;
mod constraints;
mod expr;
mod kinds;
mod op;
mod record;
mod table;
mod types;
mod value;

pub(super) use record::Encoder;
