//! The source of the types for a schema, and where it is written.

use rupa_migrate::DatabaseSchema;

use super::declared::Declared;
use super::history::{self, Migration};
use super::{SchemaError, SchemaOptions, kept, keys, render, resolve, types};
use crate::{Error, out};

/// Subdirectory of `OUT_DIR` that `include_schema!` reads generated types from.
const GENERATED_DIR: &str = "rupa-schema";

/// Writes `source`, the types of `stream`, into `OUT_DIR`.
pub(crate) fn write(stream: &str, source: &str) -> Result<(), Error> {
    out::write(GENERATED_DIR, stream, source)
}

/// The source of the types `history` leaves behind, and the warnings
/// generating them.
pub(crate) fn from_history(
    history: &[Migration<'_>],
    options: &SchemaOptions,
) -> Result<(String, Vec<String>), SchemaError> {
    let mut folded = history::fold(options.engine, options.planned, history)?;
    let (declared, warnings) = Declared::apply(folded.enums, &mut folded.schema);

    folded.warnings.extend(warnings);

    Ok((
        generate(&folded.schema, options, &declared)?,
        folded.warnings,
    ))
}

/// The source of the types for `schema`, whose enums the migrations
/// declare as `declared`.
pub(super) fn generate(
    schema: &DatabaseSchema,
    options: &SchemaOptions,
    declared: &Declared,
) -> Result<String, SchemaError> {
    let labels = resolve::labels(schema, options)?;
    let kept = kept::Kept::new(schema, options, &labels)?;
    let types = types::build(schema, options, &kept, declared)?;
    let mut items = resolve::items(schema, options, &labels, &types)?;

    types.check_names(&items)?;
    keys::resolve(&mut items);

    Ok(render::source(&types, &items))
}
