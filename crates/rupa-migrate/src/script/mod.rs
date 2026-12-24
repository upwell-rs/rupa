//! What a migration script may hold, and where its statements end.

mod error;
mod mysql;
mod postgres;
mod split;
mod sqlite;

use error::forbidden;
pub use error::{ScriptError, ScriptRule};
pub use split::{split_script, validate_script};

/// Whether `name` starts with the reserved `_rupa_` prefix, in any case.
pub(crate) fn reserved(name: &str) -> bool {
    name.as_bytes()
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"_rupa_"))
}

#[cfg(test)]
mod tests;
