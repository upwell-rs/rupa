//! The derives of generated entities, enums and composites: those rupa
//! writes, and those options add, each once.

use super::said::Own;
use super::text::{Derive, Site};
use super::{SchemaError, TableOptions, text};

/// A derive rupa writes: its name, the path rupa writes, and the paths, as
/// [`Derive::path`] joins them, that name the same derive.
pub(super) type BuiltIn = (&'static str, &'static str, &'static [&'static str]);

/// `EnumValue`, as rupa writes it.
const ENUM_VALUE: BuiltIn = (
    "EnumValue",
    "__rupa::EnumValue",
    &["EnumValue", "rupa::EnumValue", "__rupa::EnumValue"],
);
const ENUM_SET_TYPE: BuiltIn = (
    "EnumSetType",
    "::enumset::EnumSetType",
    &["EnumSetType", "enumset::EnumSetType"],
);
const ENTITY: BuiltIn = (
    "Entity",
    "__rupa::Entity",
    &["Entity", "rupa::Entity", "__rupa::Entity"],
);
const COMPOSITE: BuiltIn = (
    "Composite",
    "__rupa::Composite",
    &["Composite", "rupa::Composite", "__rupa::Composite"],
);
const DEBUG: BuiltIn = (
    "Debug",
    "::std::fmt::Debug",
    &["Debug", "std::fmt::Debug", "core::fmt::Debug"],
);
const CLONE: BuiltIn = (
    "Clone",
    "::std::clone::Clone",
    &["Clone", "std::clone::Clone", "core::clone::Clone"],
);
const COPY: BuiltIn = (
    "Copy",
    "::std::marker::Copy",
    &["Copy", "std::marker::Copy", "core::marker::Copy"],
);
const PARTIAL_EQ: BuiltIn = (
    "PartialEq",
    "::std::cmp::PartialEq",
    &["PartialEq", "std::cmp::PartialEq", "core::cmp::PartialEq"],
);
const EQ: BuiltIn = (
    "Eq",
    "::std::cmp::Eq",
    &["Eq", "std::cmp::Eq", "core::cmp::Eq"],
);
const HASH: BuiltIn = (
    "Hash",
    "::std::hash::Hash",
    &["Hash", "std::hash::Hash", "core::hash::Hash"],
);

/// The derives every entity has.
pub(super) const BUILT_IN: [BuiltIn; 3] = [DEBUG, CLONE, ENTITY];
/// The derives of an enum only labels are stored of.
pub(super) const ENUM: [BuiltIn; 7] = [ENUM_VALUE, DEBUG, CLONE, COPY, PARTIAL_EQ, EQ, HASH];
/// The derives of an enum a set uses. The first [`SET_ENUM_WRITTEN`] are
/// written; `EnumSetType` brings the others.
pub(super) const SET_ENUM: [BuiltIn; 8] = [
    ENUM_VALUE,
    ENUM_SET_TYPE,
    DEBUG,
    HASH,
    CLONE,
    COPY,
    PARTIAL_EQ,
    EQ,
];
/// How many of [`SET_ENUM`] are written.
pub(super) const SET_ENUM_WRITTEN: usize = 4;
/// The derives of a composite.
pub(super) const COMPOSITE_STRUCT: [BuiltIn; 4] = [COMPOSITE, DEBUG, CLONE, PARTIAL_EQ];

/// The derives of an entity: the schema's, `shared`, then the migrations',
/// `said`, then the table's, each once.
pub(super) fn entity(
    label: &str,
    options: &TableOptions,
    shared: &[Derive],
    said: &[Derive],
) -> Result<Vec<String>, SchemaError> {
    let site = Site::table("TableOptions::derive", label);
    let own = options
        .derives
        .iter()
        .map(|path| text::derive(site, path))
        .collect::<Result<Vec<_>, _>>()?;

    kept(shared.iter().chain(said).chain(&own), &BUILT_IN)
}

/// The derives and attributes of a generated enum or composite: those the
/// migrations give it, `said`, then `derives` and `attributes` as its options
/// give them at `derive_site` and `attribute_site`, each derive once and none
/// of `built_in`.
pub(super) fn of_type(
    derive_site: Site<'_>,
    attribute_site: Site<'_>,
    derives: &[String],
    attributes: &[String],
    said: Own<'_>,
    built_in: &[BuiltIn],
) -> Result<(Vec<String>, Vec<String>), SchemaError> {
    let given = derives
        .iter()
        .map(|path| text::derive(derive_site, path))
        .collect::<Result<Vec<_>, _>>()?;
    let attributes = said
        .attributes
        .into_iter()
        .map(Ok)
        .chain(
            attributes
                .iter()
                .map(|attribute| text::attributes(attribute_site, attribute)),
        )
        .collect::<Result<_, _>>()?;

    Ok((
        kept(said.derives.iter().chain(&given), built_in)?,
        attributes,
    ))
}

/// The derives of `given` that `built_in` doesn't have, each once.
fn kept<'d>(
    given: impl IntoIterator<Item = &'d Derive>,
    built_in: &[BuiltIn],
) -> Result<Vec<String>, SchemaError> {
    let mut kept: Vec<&Derive> = Vec::new();

    for derive in given {
        if !repeated(built_in, &kept, derive)? {
            kept.push(derive);
        }
    }

    Ok(kept.iter().map(|derive| derive.written.clone()).collect())
}

/// Whether `derive` is one of `built_in` or of `kept`, which is written
/// once. Another derive of the same name is refused, since one would hide
/// the other.
fn repeated(built_in: &[BuiltIn], kept: &[&Derive], derive: &Derive) -> Result<bool, SchemaError> {
    let clash = |first: &str| SchemaError::DeriveClash {
        first: first.to_owned(),
        second: derive.written.clone(),
    };

    if let Some((_, written, paths)) = built_in.iter().find(|(name, ..)| *name == derive.name) {
        return match paths.contains(&derive.path.as_str()) {
            true => Ok(true),
            false => Err(clash(written)),
        };
    }

    match kept.iter().find(|other| other.name == derive.name) {
        Some(other) if other.path == derive.path => Ok(true),
        Some(other) => Err(clash(&other.written)),
        None => Ok(false),
    }
}
