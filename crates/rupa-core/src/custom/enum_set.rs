//! Set columns: an [`EnumSet`] of an [`EnumValue`], a bitmap of its
//! variants.

use std::marker::PhantomData;

use enumset::{EnumSet, EnumSetType};

use super::{CustomType, EnumValue, LabelBits, LabelSet, SetBits, UnknownBit, UnknownLabel};
use crate::error::DecodeError;
use crate::expr::collection::Collection;
use crate::expr::collection::{SET_CONTAINS_ALL, SET_OVERLAPS};
use crate::ir::DslFnDef;
use crate::value::{Comparable, ScalarColumn, SqlType, Value};

/// The set type of the labels of `E`, as one constant per `E`.
struct SetOf<E>(PhantomData<fn() -> E>);

impl<E: EnumValue + EnumSetType> SetOf<E> {
    const TYPE: &'static CustomType = {
        fits_in_a_set::<E>();

        &CustomType::set(E::TYPE)
    };
}

/// Refuses, at compile time, an enum with a bit past 63, which no set
/// column holds.
const fn fits_in_a_set<E: EnumSetType>() {
    if EnumSet::<E>::bit_width() > 64 {
        panic!("a set column holds an enum of at most 64 variants, each of a bit below 64");
    }
}

/// A set of an enum's labels: `BIT(64)` on PostgreSQL, `SET(..)` on MySQL
/// and `INTEGER` on SQLite. An enum of more than 64 variants, or with a bit
/// past 63, does not compile as one.
///
/// PostgreSQL and SQLite store the set's bits, so a variant must keep its
/// bit: add variants last, or give them discriminants. A bit without a
/// variant is read as [`UnknownBit`], and a MySQL label the enum lacks as
/// [`UnknownLabel`].
impl<E: EnumValue + EnumSetType> ScalarColumn for EnumSet<E> {
    type Base = Self;
    const SQL_TYPE: SqlType = SqlType::Custom(SetOf::<E>::TYPE);

    fn to_value(&self) -> Value {
        let labels = self.iter().fold(0, |labels, variant| {
            labels | 1 << variant.enum_label().position()
        });

        Value::Set(LabelSet::new(
            SetOf::<E>::TYPE,
            SetBits(self.as_u64()),
            LabelBits(labels),
        ))
    }

    fn from_value(value: Value) -> Result<Self, DecodeError> {
        let bits = match value {
            Value::Set(set) => set.bits(),
            Value::I64(bits) => bits.cast_unsigned(),
            Value::Text(text) => return from_labels(&text),
            other => return Err(DecodeError::type_mismatch(Self::SQL_TYPE, &other)),
        };

        EnumSet::try_from_u64(bits)
            .ok_or_else(|| UnknownBit::new(bits & !EnumSet::<E>::all().as_u64(), E::NAME).into())
    }
}

/// The set of the labels in `text`, separated by commas, as MySQL gives a
/// `SET(..)`.
fn from_labels<E: EnumValue + EnumSetType>(text: &str) -> Result<EnumSet<E>, DecodeError> {
    if text.is_empty() {
        return Ok(EnumSet::empty());
    }

    text.split(',')
        .map(|label| {
            E::from_label(label).ok_or_else(|| UnknownLabel::new(label.to_owned(), E::NAME).into())
        })
        .collect()
}

/// Sets compare as their bits.
impl<E: EnumValue + EnumSetType> Comparable for EnumSet<E> {}

impl<E: EnumValue + EnumSetType> Collection for EnumSet<E> {
    const CONTAINS_ALL: &'static DslFnDef = &SET_CONTAINS_ALL;
    const OVERLAPS: &'static DslFnDef = &SET_OVERLAPS;

    fn empty() -> Self {
        EnumSet::empty()
    }
}
