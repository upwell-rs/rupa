//! The bits a set keeps for the labels of an enum.

use std::hash::{Hash, Hasher};

/// The bit of each label of an enum, if the enum says it.
///
/// Any two are equal and hash alike: they say how an application writes its
/// sets, not which type it is, so two enums of one type stay one type
/// whatever their discriminants are.
#[derive(Debug, Clone, Copy)]
pub(super) struct SaidBits(pub(super) Option<&'static [i64]>);

impl PartialEq for SaidBits {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for SaidBits {}

impl Hash for SaidBits {
    fn hash<H: Hasher>(&self, _state: &mut H) {}
}

/// The bits `#[enumset(map = "compact")]` gives variants of `discriminants`:
/// one below their number is its own bit, and each other variant takes the
/// lowest bit left.
pub const fn compact_bits<const N: usize>(discriminants: [i64; N]) -> [i64; N] {
    let mut bits = discriminants;
    let mut next = 0;
    let mut at = 0;

    while at < N {
        if !is_own_bit(discriminants[at], N) {
            while holds(&discriminants, next) {
                next += 1;
            }

            bits[at] = next;
            next += 1;
        }

        at += 1;
    }

    bits
}

/// Whether a variant of `discriminant`, one of `variants`, keeps it as its
/// bit.
const fn is_own_bit(discriminant: i64, variants: usize) -> bool {
    discriminant >= 0 && discriminant.cast_unsigned() < variants as u64
}

const fn holds(discriminants: &[i64], bit: i64) -> bool {
    let mut at = 0;

    while at < discriminants.len() {
        if discriminants[at] == bit {
            return true;
        }

        at += 1;
    }

    false
}
