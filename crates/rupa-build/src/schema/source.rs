//! The source of the types for a schema, and where it is written.

use rupa_migrate::DatabaseSchema;

use super::declared::Declared;
use super::history::{self, Migration};
use super::warning::Warning;
use super::{SchemaError, SchemaOptions, kept, keys, render, resolve, types};
use crate::{Error, out};

/// Subdirectory of `OUT_DIR` that `include_schema!` reads generated types from.
const GENERATED_DIR: &str = "rupa-schema";

/// Writes the source `generate` makes, the types of `stream`, into `OUT_DIR`.
/// Its warnings are reported even if it fails, since they may tell why.
pub(crate) fn compile(
    stream: &str,
    generate: impl FnOnce(&mut Vec<Warning>) -> Result<String, Error>,
) -> Result<(), Error> {
    let mut warnings = Vec::new();
    let source = generate(&mut warnings);

    for warning in &warnings {
        out::warn(&warning.to_string());
    }

    out::write(GENERATED_DIR, stream, &source?)
}

/// The source of the types `history` leaves behind.
pub(crate) fn from_history(
    history: &[Migration<'_>],
    options: &SchemaOptions,
    warnings: &mut Vec<Warning>,
) -> Result<String, SchemaError> {
    let mut folded = history::fold(options.engine, options.planned, history, warnings)?;
    let mut declared = Declared::default();

    warnings.extend(declared.apply(folded.enums, &mut folded.schema));
    warnings.extend(declared.say(folded.attributes, &folded.schema));
    declared.keep_bits(folded.unnamed_sets);

    generate(&folded.schema, options, &declared, warnings)
}

/// The source of the types for `schema`, of which the migrations declare
/// `declared`.
pub(super) fn generate(
    schema: &DatabaseSchema,
    options: &SchemaOptions,
    declared: &Declared,
    warnings: &mut Vec<Warning>,
) -> Result<String, SchemaError> {
    let labels = resolve::labels(schema, options)?;
    let kept = kept::Kept::new(schema, options, &labels)?;
    let types = types::build(schema, options, &kept, declared, warnings)?;
    let mut items = resolve::items(schema, options, &labels, &types)?;

    types.check_names(&items)?;
    keys::resolve(&mut items);

    Ok(render::source(&types, &items))
}
