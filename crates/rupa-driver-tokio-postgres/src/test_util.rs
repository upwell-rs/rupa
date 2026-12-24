//! What the tests of the wire formats build their values with.

/// The length `len`, then `bytes`: an element of an array, or a bit string.
pub(crate) fn length_prefixed(len: i32, bytes: &[u8]) -> Vec<u8> {
    let mut raw = len.to_be_bytes().to_vec();

    raw.extend_from_slice(bytes);

    raw
}
