//! The bits `#[derive(EnumValue)]` says a set keeps for the labels of an
//! enum are those `enumset` gives its variants.

use enumset::{EnumSet, EnumSetType};
use rupa::core::custom::CustomType;
use rupa::prelude::*;

/// Declares an enum with `$options` for `enumset`, and checks that each label's
/// bit is the one a set of its variant has.
macro_rules! bits_of_a_set {
    ($($test:ident: $(#[$options:meta])? { $($variant:ident $(= $number:literal)?),+ } is $bits:expr;)+) => {$(
        #[test]
        fn $test() {
            /// The enum under test.
            #[derive(EnumValue, EnumSetType, Debug)]
            $(#[$options])?
            enum E { $($variant $(= $number)?),+ }

            let said = E::TYPE.bits().expect("the bits of a derived enum");
            let kept: Vec<i64> = [$(E::$variant),+]
                .map(|variant| i64::from(EnumSet::only(variant).as_u64().trailing_zeros()))
                .to_vec();

            assert_eq!(kept, $bits);
            assert_eq!(said, kept);
        }
    )+};
}

bits_of_a_set! {
    positions_are_bits: { A, B, C } is [0, 1, 2];
    a_discriminant_is_a_bit: { New = 2, Open = 0, Done } is [2, 0, 1];
    msb_counts_down: #[enumset(map = "msb", repr = "u16")] { A, B = 5 } is [15, 10];
    a_mask_is_a_bit: #[enumset(map = "mask")] { A = 4, B = 1, C = 64 } is [2, 0, 6];
    compact_fills_up: #[enumset(map = "compact")] { A = 40, B = 0, C = 90, D = 2 } is [1, 0, 3, 2];
    other_options_change_nothing: #[enumset(no_ops, serialize_repr = "u64")] { A = 3, B = 1 } is [3, 1];
}

/// An enum that is in no set, so its discriminants may be any number.
#[derive(EnumValue, Debug)]
#[repr(i32)]
#[allow(dead_code, reason = "only its type is read")]
enum Code {
    Lost = -1,
    Found = 200,
}

#[test]
fn bits_change_neither_the_type_nor_what_it_equals() {
    let plain = CustomType::enumeration(&["Lost", "Found"]);

    assert_eq!(Code::TYPE.bits(), Some(&[-1, 200][..]));
    assert_eq!(plain.bits(), None);
    assert_eq!(*Code::TYPE, plain);
    assert_eq!(*Code::TYPE, plain.with_bits(&[7, 9]));
}

#[test]
#[should_panic(expected = "one bit for each label")]
fn every_label_needs_a_bit() {
    let _ = CustomType::enumeration(&["a", "b"]).with_bits(&[0]);
}
