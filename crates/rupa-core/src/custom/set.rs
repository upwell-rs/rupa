//! [`LabelSet`]: a value of a set column in its two forms, [`SetBits`] and
//! [`LabelBits`], and why one can't be read.

use super::CustomType;

/// A value of a set column: which labels of its enum it holds, in the two
/// forms engines store.
///
/// PostgreSQL and SQLite store [`bits`](Self::bits), the set's own bit for
/// each variant, which never changes when a label is added. MySQL stores
/// its `SET(..)` as [`labels`](Self::labels), one bit per label in the
/// order the column lists them, which is the enum's order of labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LabelSet {
    ty: &'static CustomType,
    bits: u64,
    labels: u64,
}

impl LabelSet {
    /// The set of `ty` that is `bits` as the set stores it, and `labels` by
    /// the position of each label.
    ///
    /// # Panics
    ///
    /// If `ty` is no set type.
    pub fn new(ty: &'static CustomType, bits: SetBits, labels: LabelBits) -> Self {
        assert!(ty.is_set(), "a set value is of a set type");

        Self {
            ty,
            bits: bits.0,
            labels: labels.0,
        }
    }

    /// The set type.
    pub fn ty(&self) -> &'static CustomType {
        self.ty
    }

    /// The set's bits, as PostgreSQL and SQLite store them.
    pub fn bits(&self) -> u64 {
        self.bits
    }

    /// One bit per label it holds, at the label's position: the number
    /// MySQL stores for a `SET(..)`. MySQL compares a `SET` as a signed
    /// integer, so drivers bind these bits as an `i64`.
    pub fn labels(&self) -> u64 {
        self.labels
    }
}

/// A set's own bit for each variant it holds, as PostgreSQL and SQLite
/// store it: [`LabelSet::bits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SetBits(pub u64);

/// One bit per label a set holds, at the label's position in its enum, as
/// MySQL stores a `SET(..)`: [`LabelSet::labels`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LabelBits(pub u64);

/// The database held a set with a bit the Rust enum has no variant for,
/// such as one a later version of the application added.
#[non_exhaustive]
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the bits {bits:#x} of a set are no variants of `{name}`")]
pub struct UnknownBit {
    /// The bits without a variant.
    pub bits: u64,
    /// The Rust enum's name.
    pub name: &'static str,
}

impl UnknownBit {
    /// `bits` are no variants of the enum `name`.
    pub fn new(bits: u64, name: &'static str) -> Self {
        Self { bits, name }
    }
}
