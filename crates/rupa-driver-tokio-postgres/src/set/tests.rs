use rupa_core::custom::{CustomType, LabelBits, SetBits};

use super::*;

/// An enum of two labels.
static FLAGS: CustomType = CustomType::enumeration(&["a", "b"]);

/// A set of [`FLAGS`].
static FLAG_SET: CustomType = CustomType::set(&FLAGS);

/// A bit string of `len` bits, then `packed`.
fn bit_string(len: i32, packed: &[u8]) -> Vec<u8> {
    let mut raw = len.to_be_bytes().to_vec();

    raw.extend_from_slice(packed);

    raw
}

/// The outcome of reading `raw` as a set's bits.
fn read_raw(raw: &[u8]) -> Result<u64, MalformedBits> {
    read(Bits(raw)).map_err(|e| match e {
        ReadError::MalformedBits(malformed) => malformed,
        other => panic!("expected malformed bits, got {other}"),
    })
}

#[test]
fn a_set_written_reads_back() {
    let set = LabelSet::new(&FLAG_SET, SetBits(0b101 | 1 << 63), LabelBits(0b11));
    let mut out = BytesMut::new();

    write(&set, &Type::BIT, &mut out).expect("a set writes as bit");

    assert_eq!(read_raw(&out), Ok(0b101 | 1 << 63));
}

#[test]
fn a_short_bit_string_reads_its_bits() {
    assert_eq!(read_raw(&bit_string(3, &[0b1010_0000])), Ok(0b101));
}

#[test]
fn a_bit_string_that_holds_no_set_says_how() {
    let cases = [
        (vec![0, 0, 0], MalformedBits::Truncated),
        (bit_string(16, &[0]), MalformedBits::Truncated),
        (bit_string(65, &[0; 9]), MalformedBits::TooLong),
        (bit_string(64, &[0; 9]), MalformedBits::TooLong),
        (bit_string(-1, &[]), MalformedBits::Length),
    ];

    for (raw, expected) in cases {
        assert_eq!(read_raw(&raw), Err(expected), "{raw:?}");
    }
}

#[test]
fn a_set_is_never_written_as_another_type() {
    let set = LabelSet::new(&FLAG_SET, SetBits(1), LabelBits(1));
    let mut out = BytesMut::new();
    let Err(error) = write(&set, &Type::INT8, &mut out) else {
        panic!("a set is no int8");
    };

    assert!(
        matches!(
            error.downcast_ref::<SetWriteError>(),
            Some(SetWriteError::NotBits(ty)) if *ty == Type::INT8
        ),
        "{error}"
    );
}
