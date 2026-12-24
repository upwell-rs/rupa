//! Lock keys and the stable hash that maps them onto each engine's key
//! space.

use std::fmt;
use std::fmt::Write as _;

use bytes::Bytes;

/// The longest namespace a [`LockNamespace`] accepts, so that a MySQL lock
/// name (`<namespace>:<16 hex digits>`) stays within MySQL's 64 characters.
pub const MAX_NAMESPACE_LEN: usize = 32;

/// The namespace prefix RUPA reserves for its own locks, such as the
/// migration runner's.
pub const RESERVED_PREFIX: &str = "_rupa_";

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 64-bit FNV-1a of `bytes`, the hash behind every [`LockKey`].
///
/// ```
/// use rupa_core::lock::fnv1a64;
///
/// assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
/// assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
/// ```
pub const fn fnv1a64(bytes: &[u8]) -> u64 {
    fnv1a64_from(FNV_OFFSET, bytes)
}

/// Continues an FNV-1a hash in state `hash` over `bytes`.
const fn fnv1a64_from(mut hash: u64, bytes: &[u8]) -> u64 {
    let mut i = 0;

    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }

    hash
}

/// Why a namespace was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NamespaceError {
    /// The namespace is empty or longer than [`MAX_NAMESPACE_LEN`].
    #[error("a lock namespace has 1 to {MAX_NAMESPACE_LEN} characters")]
    Length,
    /// The namespace has a character other than lowercase ASCII letters,
    /// digits, `_`, `-` and `.`, or starts with something other than a
    /// letter or `_`.
    #[error(
        "a lock namespace starts with a lowercase letter or `_` and has only lowercase letters, digits, `_`, `-` and `.`"
    )]
    Character,
    /// The namespace starts with [`RESERVED_PREFIX`].
    #[error("lock namespaces starting with `{RESERVED_PREFIX}` are reserved for RUPA")]
    Reserved,
}

/// The namespace of a [`LockKey`]: what kind of thing is locked, such as
/// `"stack"` or `"billing.invoice"`.
///
/// One to [`MAX_NAMESPACE_LEN`] characters: lowercase ASCII letters,
/// digits, `_`, `-` and `.`, starting with a letter or `_`. Namespaces
/// starting with [`RESERVED_PREFIX`] belong to RUPA.
///
/// [`new`](Self::new) is `const`, so a namespace declared as a constant is
/// checked at compile time:
///
/// ```
/// use rupa_core::lock::LockNamespace;
///
/// const STACK: LockNamespace = LockNamespace::new("stack");
///
/// assert_eq!(STACK.as_str(), "stack");
/// ```
///
/// ```compile_fail
/// use rupa_core::lock::LockNamespace;
///
/// const BAD: LockNamespace = LockNamespace::new("Stack");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LockNamespace(&'static str);

impl LockNamespace {
    /// The namespace `name`.
    ///
    /// # Panics
    ///
    /// If `name` is not a valid namespace (see [`try_new`](Self::try_new));
    /// in a `const`, that is a compile error.
    pub const fn new(name: &'static str) -> Self {
        match Self::try_new(name) {
            Ok(namespace) => namespace,
            Err(NamespaceError::Length) => panic!("a lock namespace has 1 to 32 characters"),
            Err(NamespaceError::Reserved) => {
                panic!("lock namespaces starting with `_rupa_` are reserved for RUPA")
            }
            Err(NamespaceError::Character) => panic!(
                "a lock namespace starts with a lowercase letter or `_` and has only lowercase letters, digits, `_`, `-` and `.`"
            ),
        }
    }

    /// The namespace `name`, or why it is invalid.
    pub const fn try_new(name: &'static str) -> Result<Self, NamespaceError> {
        let bytes = name.as_bytes();

        if bytes.is_empty() || bytes.len() > MAX_NAMESPACE_LEN {
            return Err(NamespaceError::Length);
        }

        if !matches!(bytes[0], b'a'..=b'z' | b'_') {
            return Err(NamespaceError::Character);
        }

        let mut i = 0;

        while i < bytes.len() {
            if !matches!(bytes[i], b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.') {
                return Err(NamespaceError::Character);
            }

            i += 1;
        }

        if starts_with(bytes, RESERVED_PREFIX.as_bytes()) {
            return Err(NamespaceError::Reserved);
        }

        Ok(Self(name))
    }

    /// The namespace as written.
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    /// The key for `value` in this namespace.
    pub fn key(self, value: impl LockValue) -> LockKey {
        LockKey::new(self, value)
    }
}

const fn starts_with(bytes: &[u8], prefix: &[u8]) -> bool {
    if bytes.len() < prefix.len() {
        return false;
    }

    let mut i = 0;

    while i < prefix.len() {
        if bytes[i] != prefix[i] {
            return false;
        }

        i += 1;
    }

    true
}

impl fmt::Debug for LockNamespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.0, f)
    }
}

impl fmt::Display for LockNamespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// A value that identifies one lock within a [`LockNamespace`], hashed as
/// bytes:
///
/// - integers as their decimal ASCII digits (`42`, `-7`), so `42_i64` and
///   `"42"` name the same lock;
/// - strings as their UTF-8 bytes;
/// - byte slices as they are;
/// - UUIDs (feature `uuid`) as their lowercase hyphenated text
///   (`67e55044-10b1-426f-9247-bb680e5fe0c8`).
pub trait LockValue {
    /// Feeds the value's bytes to `hash`.
    fn hash_into(&self, hash: &mut KeyHasher);
}

/// The running hash of a [`LockKey`]; see [`LockValue`].
#[derive(Debug)]
pub struct KeyHasher(u64);

impl KeyHasher {
    /// Adds `bytes` to the hash.
    pub fn write(&mut self, bytes: &[u8]) {
        self.0 = fnv1a64_from(self.0, bytes);
    }
}

/// Formatted values (integers) hash as their text, streamed: no buffer.
impl fmt::Write for KeyHasher {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.write(text.as_bytes());

        Ok(())
    }
}

impl<T: LockValue + ?Sized> LockValue for &T {
    fn hash_into(&self, hash: &mut KeyHasher) {
        (**self).hash_into(hash);
    }
}

impl LockValue for str {
    fn hash_into(&self, hash: &mut KeyHasher) {
        hash.write(self.as_bytes());
    }
}

impl LockValue for String {
    fn hash_into(&self, hash: &mut KeyHasher) {
        hash.write(self.as_bytes());
    }
}

impl LockValue for [u8] {
    fn hash_into(&self, hash: &mut KeyHasher) {
        hash.write(self);
    }
}

impl LockValue for Vec<u8> {
    fn hash_into(&self, hash: &mut KeyHasher) {
        hash.write(self);
    }
}

impl LockValue for Bytes {
    fn hash_into(&self, hash: &mut KeyHasher) {
        hash.write(self);
    }
}

macro_rules! decimal_values {
    ($($ty:ty),*) => {$(
        impl LockValue for $ty {
            fn hash_into(&self, hash: &mut KeyHasher) {
                write!(hash, "{self}").expect("hashing never fails");
            }
        }
    )*};
}

decimal_values!(i8, i16, i32, i64, i128, u8, u16, u32, u64, u128);

#[cfg(feature = "uuid")]
impl LockValue for uuid::Uuid {
    fn hash_into(&self, hash: &mut KeyHasher) {
        let mut buffer = uuid::Uuid::encode_buffer();

        hash.write(self.hyphenated().encode_lower(&mut buffer).as_bytes());
    }
}

/// What an application locks: a namespace and a value, such as stack `42`.
///
/// A key is hashed once, when it is made, with 64-bit FNV-1a over the
/// namespace, one zero byte and the value's bytes (see [`LockValue`]):
///
/// ```text
/// hash = fnv1a64(namespace ++ 0x00 ++ value)
/// ```
///
/// Engines see the hash, never the value:
///
/// - **PostgreSQL:** the two-key advisory lock `(hash >> 32, hash & 0xffffffff)`,
///   each half reinterpreted as a signed `int4` ([`pg_keys`](Self::pg_keys)).
///   Two-key locks never collide with single-`bigint` ones such as the
///   migration runner's.
/// - **MySQL:** the named lock `<namespace>:<hash as 16 lowercase hex digits>`
///   ([`mysql_name`](Self::mysql_name)), at most 49 characters.
///
/// The format is stable: a service in another language that computes the
/// same hash takes the same lock. Changing it is a breaking change, and the
/// tests pin known keys.
///
/// # Collisions
///
/// FNV-1a is fast and stable, not cryptographic: values can be crafted so
/// that two of them hash alike (chance collisions only become likely
/// around 2^32 distinct values). Two values that collide
/// take the same lock, so a collision only over-serializes: their holders
/// wait for each other as if they had locked the same thing. It never
/// breaks exclusion, since equal values always hash alike. On MySQL the
/// lock name carries the namespace, so keys of different namespaces never
/// collide; on PostgreSQL only the hash reaches the engine, so they can.
///
/// Where denial of service matters, don't key locks on values an attacker
/// chooses (a user-supplied name, a request field): someone who can pick
/// colliding values can make an unrelated request wait on theirs, up to
/// its lock timeout. Key on identifiers your system assigns, such as
/// database ids, or look the attacker's value up first.
///
/// ```
/// use rupa_core::lock::{LockKey, LockNamespace};
///
/// const STACK: LockNamespace = LockNamespace::new("stack");
///
/// let key = LockKey::new(STACK, 42);
///
/// assert_eq!(key, STACK.key("42"));
/// assert_eq!(key.mysql_name(), format!("stack:{:016x}", key.hash()));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LockKey {
    namespace: LockNamespace,
    hash: u64,
}

impl LockKey {
    /// The key for `value` in `namespace`.
    pub fn new(namespace: LockNamespace, value: impl LockValue) -> Self {
        let mut hash = KeyHasher(fnv1a64_from(FNV_OFFSET, namespace.0.as_bytes()));

        hash.write(&[0]);
        value.hash_into(&mut hash);

        Self {
            namespace,
            hash: hash.0,
        }
    }

    /// The key's namespace.
    pub const fn namespace(&self) -> LockNamespace {
        self.namespace
    }

    /// The key's 64-bit hash.
    pub const fn hash(&self) -> u64 {
        self.hash
    }

    /// The PostgreSQL two-key advisory lock: the hash's high and low 32
    /// bits, each as a signed `int4`.
    pub const fn pg_keys(&self) -> (i32, i32) {
        ((self.hash >> 32) as u32 as i32, self.hash as u32 as i32)
    }

    /// The MySQL named lock: `<namespace>:<hash as 16 lowercase hex digits>`.
    pub fn mysql_name(&self) -> String {
        let mut name = String::with_capacity(self.namespace.0.len() + 17);

        write!(name, "{}:{:016x}", self.namespace.0, self.hash).expect("writing to a String");

        name
    }
}

impl fmt::Display for LockKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{:016x}", self.namespace.0, self.hash)
    }
}
