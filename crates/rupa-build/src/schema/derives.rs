//! The derives of generated enums and composites: those rupa writes, and
//! those options add, each once.

use super::SchemaError;
use super::resolve::{BuiltIn, repeated};
use super::text::Derive;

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

/// The derives of `given` that `built_in` doesn't have, each once.
pub(super) fn kept(given: &[Derive], built_in: &[BuiltIn]) -> Result<Vec<String>, SchemaError> {
    let mut kept: Vec<&Derive> = Vec::new();

    for derive in given {
        if !repeated(built_in, &kept, derive)? {
            kept.push(derive);
        }
    }

    Ok(kept.iter().map(|derive| derive.written.clone()).collect())
}
