//! [`TypeName`]: what a PostgreSQL type is called, checked in constants.

/// The name of a PostgreSQL type, with the schema it is in if that is
/// given, and both quoted for SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeName {
    schema: Option<&'static str>,
    name: &'static str,
    quoted: &'static str,
}

impl TypeName {
    /// The type `name`, in `schema` or, without one, wherever the search
    /// path finds it. `quoted` is the same name as an SQL identifier, which a
    /// driver sends without building it: `"order_status"` or
    /// `"sales"."order_status"`, each `"` within a part doubled.
    /// `#[derive(EnumValue)]` writes it.
    ///
    /// # Panics
    ///
    /// If `quoted` is not the quoted form of `schema` and `name`, or either is
    /// empty; in a `const`, that is a compile error.
    pub const fn new(
        schema: Option<&'static str>,
        name: &'static str,
        quoted: &'static str,
    ) -> Self {
        let bytes = quoted.as_bytes();
        let start = match schema {
            None => Some(0),
            Some(schema) => match quoted_end(schema, bytes, 0) {
                Some(end) if end < bytes.len() && bytes[end] == b'.' => Some(end + 1),
                _ => None,
            },
        };
        let end = match start {
            Some(start) => quoted_end(name, bytes, start),
            None => None,
        };

        match end {
            Some(end) if end == bytes.len() => {}
            _ => panic!("`quoted` is not the type's schema and name as quoted SQL identifiers"),
        }

        Self {
            schema,
            name,
            quoted,
        }
    }

    /// The schema, if one was given.
    pub const fn schema(self) -> Option<&'static str> {
        self.schema
    }

    /// The type's name within its schema.
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The name as an SQL identifier, with its schema if one was given.
    pub const fn quoted(self) -> &'static str {
        self.quoted
    }
}

/// Where `part`, quoted as an identifier, ends in `quoted` if it starts at
/// `at`.
const fn quoted_end(part: &str, quoted: &[u8], mut at: usize) -> Option<usize> {
    let part = part.as_bytes();
    let mut i = 0;

    if part.is_empty() || at >= quoted.len() || quoted[at] != b'"' {
        return None;
    }

    at += 1;

    while i < part.len() {
        if at >= quoted.len() || quoted[at] != part[i] {
            return None;
        }

        at += 1;

        if part[i] == b'"' {
            if at >= quoted.len() || quoted[at] != b'"' {
                return None;
            }

            at += 1;
        }

        i += 1;
    }

    if at < quoted.len() && quoted[at] == b'"' {
        Some(at + 1)
    } else {
        None
    }
}

/// `a == b`, usable in constants.
pub(crate) const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;

    if a.len() != b.len() {
        return false;
    }

    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }

        i += 1;
    }

    true
}
