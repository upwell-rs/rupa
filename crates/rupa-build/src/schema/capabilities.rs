//! Which statements a generated entity supports.

use std::ops::{BitOr, BitOrAssign};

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

    /// Each capability and its `#[entity(..)]` flag, in a fixed order.
    const FLAGS: [(Self, &'static str); 5] = [
        (Self::GET, "get"),
        (Self::INSERT, "insert"),
        (Self::UPDATE, "update"),
        (Self::UPDATE_COLUMNS, "update_columns"),
        (Self::DELETE, "delete"),
    ];

    /// The `#[entity(..)]` flags, in a fixed order.
    pub(crate) fn flags(self) -> impl Iterator<Item = &'static str> {
        Self::FLAGS
            .into_iter()
            .filter(move |(capability, _)| self.contains(*capability))
            .map(|(_, flag)| flag)
    }

    /// The capabilities of the `#[entity(..)]` flags `named`.
    pub(crate) fn of_flags(named: &[&str]) -> Self {
        Self::FLAGS
            .into_iter()
            .filter(|(_, flag)| named.contains(flag))
            .fold(Self::NONE, |all, (capability, _)| all | capability)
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
