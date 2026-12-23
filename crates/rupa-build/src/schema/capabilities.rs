//! Which statements a generated entity supports.

use std::ops::{BitOr, BitOrAssign};

use rupa_schema_syntax::Capability;

/// The `#[entity(..)]` capabilities of generated entities, combined with
/// `|`: `Capabilities::GET | Capabilities::INSERT`.
///
/// `update` is left out of a table with nothing to update, whatever is
/// asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Capabilities(u8);

impl Capabilities {
    /// None: rows can be selected, but not fetched by id or written.
    pub const NONE: Self = Self(0);
    /// `get`: rows can be fetched by id.
    pub const GET: Self = Self(1);
    /// `insert`: rows can be inserted, the entity being its own shape.
    pub const INSERT: Self = Self(1 << 1);
    /// `update`: whole rows can be written back by id.
    pub const UPDATE: Self = Self(1 << 2);
    /// `update_columns`: columns can be set without a shape.
    pub const UPDATE_COLUMNS: Self = Self(1 << 3);
    /// `delete`: rows can be deleted.
    pub const DELETE: Self = Self(1 << 4);
    /// Every capability, the default.
    pub const ALL: Self = Self(0b1_1111);

    /// Whether every capability of `other` is in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// `self` without the capabilities of `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The `#[entity(..)]` flags, in a fixed order.
    pub(crate) fn flags(self) -> impl Iterator<Item = &'static str> {
        Capability::ALL
            .into_iter()
            .filter(move |capability| self.contains(Self::of(*capability)))
            .map(Capability::flag)
    }

    /// The capabilities an `#[entity(..)]` attribute names, `named`.
    pub(crate) fn of_named(named: &[Capability]) -> Self {
        named
            .iter()
            .fold(Self::NONE, |all, capability| all | Self::of(*capability))
    }

    /// The set of `capability` alone.
    ///
    /// The parser is pinned to this crate's version, so it names no other.
    fn of(capability: Capability) -> Self {
        match capability {
            Capability::Get => Self::GET,
            Capability::Insert => Self::INSERT,
            Capability::Update => Self::UPDATE,
            Capability::UpdateColumns => Self::UPDATE_COLUMNS,
            Capability::Delete => Self::DELETE,
            _ => unreachable!("rupa-schema-syntax is of the version of rupa-build"),
        }
    }
}

impl Default for Capabilities {
    fn default() -> Self {
        Self::ALL
    }
}

impl BitOr for Capabilities {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Capabilities {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}
