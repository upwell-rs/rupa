//! Reading a driver's typed options without quoting a refused value.
//!
//! serde's default messages quote the input (`invalid type: string "..."`),
//! and an option's value may be a secret that ended up in the wrong place. The
//! errors here name the option and what it takes instead.

use std::fmt;

use serde::de::value::SeqDeserializer;
use serde::de::{
    self, DeserializeOwned, DeserializeSeed, Deserializer, Expected, IntoDeserializer, MapAccess,
    Unexpected, Visitor,
};
use serde_json::{Map, Value};

/// Reads a driver's options into `T`. No error contains an option's value.
pub(super) fn read<T: DeserializeOwned>(options: Map<String, Value>) -> serde_json::Result<T> {
    T::deserialize(OptionValue(Value::Object(options))).map_err(serde_json::Error::from)
}

/// Why an option was refused.
#[derive(Debug)]
enum OptionError {
    /// The value is of the wrong kind; what was expected instead.
    Expected(String),
    /// Any other failure, which says itself what it is about.
    Message(serde_json::Error),
}

impl OptionError {
    /// Names the option `key` in an error that only says what was expected.
    fn of(self, key: &str) -> Self {
        match self {
            Self::Expected(expected) => {
                de::Error::custom(format_args!("invalid `{key}`: expected {expected}"))
            }
            message => message,
        }
    }
}

impl From<OptionError> for serde_json::Error {
    fn from(error: OptionError) -> Self {
        match error {
            OptionError::Expected(expected) => {
                de::Error::custom(format_args!("expected {expected}"))
            }
            OptionError::Message(error) => error,
        }
    }
}

impl fmt::Display for OptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expected(expected) => write!(f, "expected {expected}"),
            Self::Message(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for OptionError {}

impl de::Error for OptionError {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self::Message(de::Error::custom(message))
    }

    fn invalid_type(_: Unexpected<'_>, expected: &dyn Expected) -> Self {
        Self::Expected(expected.to_string())
    }

    fn invalid_value(_: Unexpected<'_>, expected: &dyn Expected) -> Self {
        Self::Expected(expected.to_string())
    }

    fn unknown_variant(_: &str, expected: &'static [&'static str]) -> Self {
        Self::Expected(format!("one of `{}`", expected.join("`, `")))
    }
}

/// One value of the options, or all of them.
struct OptionValue(Value);

impl IntoDeserializer<'_, OptionError> for OptionValue {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for OptionValue {
    type Error = OptionError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, OptionError> {
        match self.0 {
            Value::Null => visitor.visit_unit(),
            Value::Bool(on) => visitor.visit_bool(on),
            Value::Number(number) => {
                if let Some(n) = number.as_u64() {
                    visitor.visit_u64(n)
                } else if let Some(n) = number.as_i64() {
                    visitor.visit_i64(n)
                } else if let Some(n) = number.as_f64() {
                    visitor.visit_f64(n)
                } else {
                    Err(OptionError::Expected("a number in range".to_owned()))
                }
            }
            Value::String(text) => visitor.visit_string(text),
            Value::Array(items) => {
                visitor.visit_seq(SeqDeserializer::new(items.into_iter().map(OptionValue)))
            }
            Value::Object(entries) => visitor.visit_map(Entries {
                rest: entries.into_iter(),
                current: None,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, OptionError> {
        match self.0 {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, OptionError> {
        visitor.visit_newtype_struct(self)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct enum
        identifier ignored_any
    }
}

/// The entries of a table, naming the key in the error of its value.
struct Entries {
    rest: serde_json::map::IntoIter,
    current: Option<(String, Value)>,
}

impl<'de> MapAccess<'de> for Entries {
    type Error = OptionError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, OptionError> {
        self.current = self.rest.next();

        self.current
            .as_ref()
            .map(|(key, _)| seed.deserialize(key.as_str().into_deserializer()))
            .transpose()
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, OptionError> {
        let (key, value) = self
            .current
            .take()
            .expect("serde asks for a value only after its key");

        seed.deserialize(OptionValue(value))
            .map_err(|error| error.of(&key))
    }
}
