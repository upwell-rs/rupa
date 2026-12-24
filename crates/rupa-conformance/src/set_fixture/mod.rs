//! Tables with set columns, on every engine: a set of an enum whose
//! discriminants leave gaps, one of 64 variants, and the first enum as an
//! earlier version of an application knew it.

use enumset::{EnumSet, EnumSetType};
use rupa::prelude::*;

/// A permission. Its discriminants leave gaps and reach bit 63: a set
/// stores the bit of each, so `Admin` is the sign bit of a 64-bit integer.
#[derive(EnumValue, EnumSetType, Debug, Hash)]
#[enum_value(rename_all = "lowercase")]
pub enum Permission {
    Read = 0,
    Write = 3,
    Share = 10,
    Admin = 63,
}

/// [`Permission`] before `Admin` was added.
#[derive(EnumValue, EnumSetType, Debug, Hash)]
#[enum_value(rename_all = "lowercase")]
pub enum EarlierPermission {
    Read = 0,
    Write = 3,
    Share = 10,
}

/// An enum of the most variants a set column holds.
#[derive(EnumValue, EnumSetType, Debug, Hash)]
#[enum_value(rename_all = "lowercase")]
pub enum Bit {
    B0,
    B1,
    B2,
    B3,
    B4,
    B5,
    B6,
    B7,
    B8,
    B9,
    B10,
    B11,
    B12,
    B13,
    B14,
    B15,
    B16,
    B17,
    B18,
    B19,
    B20,
    B21,
    B22,
    B23,
    B24,
    B25,
    B26,
    B27,
    B28,
    B29,
    B30,
    B31,
    B32,
    B33,
    B34,
    B35,
    B36,
    B37,
    B38,
    B39,
    B40,
    B41,
    B42,
    B43,
    B44,
    B45,
    B46,
    B47,
    B48,
    B49,
    B50,
    B51,
    B52,
    B53,
    B54,
    B55,
    B56,
    B57,
    B58,
    B59,
    B60,
    B61,
    B62,
    B63,
}

/// Permissions per id: a required set, a nullable one and one of 64
/// variants.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "grants",
    schema = "conformance",
    get,
    insert,
    update,
    update_columns
)]
pub struct Grant {
    #[id]
    pub id: i64,
    pub permissions: EnumSet<Permission>,
    pub previous: Option<EnumSet<Permission>>,
    pub bits: Option<EnumSet<Bit>>,
}

/// The table of [`Grant`], read and written by an application without
/// `Admin`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "grants", schema = "conformance", get, insert)]
pub struct EarlierGrant {
    #[id]
    pub id: i64,
    pub permissions: EnumSet<EarlierPermission>,
}

/// Four grants: none, every permission and every bit, `NULL`s, and two
/// permissions apart.
pub fn grants() -> Vec<Grant> {
    vec![
        Grant {
            id: 1,
            permissions: EnumSet::empty(),
            previous: Some(EnumSet::empty()),
            bits: Some(EnumSet::empty()),
        },
        Grant {
            id: 2,
            permissions: EnumSet::all(),
            previous: Some(Permission::Read | Permission::Write),
            bits: Some(EnumSet::all()),
        },
        Grant {
            id: 3,
            permissions: Permission::Write.into(),
            previous: None,
            bits: None,
        },
        Grant {
            id: 4,
            permissions: Permission::Admin | Permission::Read,
            previous: Some(Permission::Share.into()),
            bits: Some(Bit::B63 | Bit::B0 | Bit::B31),
        },
    ]
}
