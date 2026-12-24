//! [`Cursor`], a position as opaque text.

use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::CursorError;
use super::codec;
use crate::value::Value;

/// A position in a keyset-paginated query: where the next page starts.
///
/// Opaque, URL-safe text. Send it to the client as it is
/// ([`as_str`](Self::as_str), `Display`, serde) and read it back with
/// [`FromStr`] or serde; the query that takes it checks that it is its
/// own.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Cursor(pub(super) String);

impl Cursor {
    /// The cursor's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The position the cursor holds, checked to be well formed.
    pub(crate) fn position(&self) -> Result<Position, CursorError> {
        let (fingerprint, values) = codec::decode(&self.0)?;

        Ok(Position {
            fingerprint,
            values,
        })
    }
}

/// A decoded cursor: the fingerprint of its query and its key values.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Position {
    pub(super) fingerprint: u64,
    pub(super) values: Vec<Value>,
}

impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Cursor").field(&self.0).finish()
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Reads cursor text, refusing text no cursor has.
impl FromStr for Cursor {
    type Err = CursorError;

    fn from_str(text: &str) -> Result<Self, CursorError> {
        codec::decode(text)?;

        Ok(Self(text.to_owned()))
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Cursor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;

        codec::decode(&text).map_err(D::Error::custom)?;

        Ok(Self(text))
    }
}
