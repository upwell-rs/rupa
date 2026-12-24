use super::*;

/// A bit string of `len` bits, then `packed`.
fn bit_string(len: i32, packed: &[u8]) -> Vec<u8> {
    let mut raw = len.to_be_bytes().to_vec();

    raw.extend_from_slice(packed);

    raw
}

#[test]
fn a_set_written_reads_back() {
    let mut out = PgArgumentBuffer::default();

    assert!(matches!(write(0b101 | 1 << 63, &mut out), IsNull::No));
    assert_eq!(read(&out), Ok(0b101 | 1 << 63));
}

#[test]
fn a_short_bit_string_reads_its_bits() {
    assert_eq!(read(&bit_string(3, &[0b1010_0000])), Ok(0b101));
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
        assert_eq!(read(&raw), Err(expected), "{raw:?}");
    }
}
