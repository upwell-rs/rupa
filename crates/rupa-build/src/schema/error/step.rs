//! How a refused step of a `schema_change!` is named.

use rupa_migrate::FoldError;

use crate::SourcePosition;

/// What `error` says, with `at` behind the migration's name.
pub(super) fn placed(at: SourcePosition, error: &FoldError) -> String {
    let said = error.to_string();
    let rest = said.strip_prefix(&error.migration).unwrap_or(&said);

    format!("{}:{at}{rest}", error.migration)
}
