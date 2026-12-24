//! [`CustomType`]: what a type of one's own is, as constant data.

use std::ptr;

use super::EnumLabel;
use crate::schema::ColumnType;
use crate::value::{SqlType, Value};

/// A type of one's own: its name on PostgreSQL, if it has one there, and
/// what it stores.
///
/// Plain constant data, so a [`SqlType`](crate::SqlType) or a
/// [`ColumnType`](crate::schema::ColumnType) that holds one can be compared
/// and checksummed.
///
/// ```
/// use rupa_core::custom::{CustomKind, CustomType, TypeName};
///
/// const STATUS: CustomType = CustomType::enumeration(&["new", "paid"])
///     .named(TypeName::new(Some("sales"), "order_status", r#""sales"."order_status""#));
///
/// assert_eq!(STATUS.kind, CustomKind::Enum { labels: &["new", "paid"] });
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CustomType {
    /// The PostgreSQL type. Without one, a PostgreSQL column of an enum is
    /// text. MySQL and SQLite have no named types and ignore it. A composite
    /// always has one.
    pub name: Option<TypeName>,
    /// What the type stores.
    pub kind: CustomKind,
}

/// What a [`CustomType`] stores.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CustomKind {
    /// One of a fixed list of labels.
    Enum {
        /// The labels, in declaration order.
        labels: &'static [&'static str],
    },
    /// A PostgreSQL composite type: named fields, each of which may be
    /// `NULL`. Only PostgreSQL has them.
    Composite {
        /// The fields, in the order the type declares them.
        fields: &'static [CompositeField],
    },
}

/// A field of a composite [`CustomType`]: its name in the database and the
/// type of its values.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompositeField {
    /// The field's name in the database.
    pub name: &'static str,
    /// The SQL type its values are bound and read as.
    pub sql_type: SqlType,
    /// The type a schema declares it with, which can carry a length or a
    /// precision that [`sql_type`](Self::sql_type) has not.
    pub column_type: ColumnType,
}

impl CompositeField {
    /// The field `name`, of values of `sql_type`, declared as `column_type`.
    pub const fn new(name: &'static str, sql_type: SqlType, column_type: ColumnType) -> Self {
        Self {
            name,
            sql_type,
            column_type,
        }
    }
}

impl CustomType {
    /// An enum of `labels`, in declaration order, without a PostgreSQL type.
    pub const fn enumeration(labels: &'static [&'static str]) -> Self {
        Self {
            name: None,
            kind: CustomKind::Enum { labels },
        }
    }

    /// The PostgreSQL composite type `name`, of `fields` in their order.
    pub const fn composite(name: TypeName, fields: &'static [CompositeField]) -> Self {
        Self {
            name: Some(name),
            kind: CustomKind::Composite { fields },
        }
    }

    /// The same type, stored on PostgreSQL as the type `name`.
    #[must_use = "`named` returns the named type and leaves `self` as it was"]
    pub const fn named(mut self, name: TypeName) -> Self {
        self.name = Some(name);

        self
    }

    /// An enum's labels, in declaration order; none for another kind.
    pub const fn labels(&self) -> &'static [&'static str] {
        match self.kind {
            CustomKind::Enum { labels } => labels,
            CustomKind::Composite { .. } => &[],
        }
    }

    /// A composite's fields, in their order; none for another kind.
    pub const fn fields(&self) -> &'static [CompositeField] {
        match self.kind {
            CustomKind::Composite { fields } => fields,
            CustomKind::Enum { .. } => &[],
        }
    }

    /// The PostgreSQL type of a composite, which always has one.
    ///
    /// # Panics
    ///
    /// If this is no composite type.
    pub const fn composite_name(&self) -> TypeName {
        match (self.kind, self.name) {
            (CustomKind::Composite { .. }, Some(name)) => name,
            _ => panic!("only a composite type always has a PostgreSQL name"),
        }
    }

    /// Whether this is a composite type, which only PostgreSQL has.
    pub const fn is_composite(&self) -> bool {
        matches!(self.kind, CustomKind::Composite { .. })
    }

    /// The value a driver read as `text` from a column of this type, without
    /// copying it. An enum's label is a [`Value::Enum`]. Text that is none of
    /// its labels stays text, and the field it is decoded into refuses it
    /// with [`UnknownLabel`](super::UnknownLabel). A composite is never
    /// text, so the field refuses that text too.
    pub fn read_text(&'static self, text: &str) -> Value {
        match self.kind {
            CustomKind::Enum { .. } => match EnumLabel::find(self, text) {
                Some(label) => Value::Enum(label),
                None => Value::Text(text.to_owned()),
            },
            CustomKind::Composite { .. } => Value::Text(text.to_owned()),
        }
    }

    /// Whether `other` is this type, told by its address where it can be.
    pub(crate) fn is(&'static self, other: &'static Self) -> bool {
        ptr::eq(self, other) || self == other
    }

    /// `self == other`, usable in constants.
    pub(crate) const fn same(&self, other: &Self) -> bool {
        let names = match (self.name, other.name) {
            (None, None) => true,
            (Some(name), Some(other)) => str_eq(name.quoted, other.quoted),
            _ => false,
        };
        let (labels, others) = (self.labels(), other.labels());

        if !names
            || self.is_composite() != other.is_composite()
            || labels.len() != others.len()
            || !same_fields(self.fields(), other.fields())
        {
            return false;
        }

        let mut i = 0;

        while i < labels.len() {
            if !str_eq(labels[i], others[i]) {
                return false;
            }

            i += 1;
        }

        true
    }
}

/// Whether `fields` and `others` have the same names and types in the same
/// order, usable in constants.
const fn same_fields(fields: &[CompositeField], others: &[CompositeField]) -> bool {
    let mut i = 0;

    if fields.len() != others.len() {
        return false;
    }

    while i < fields.len() {
        let (field, other) = (&fields[i], &others[i]);

        if !str_eq(field.name, other.name) || !field.sql_type.same(other.sql_type) {
            return false;
        }

        i += 1;
    }

    true
}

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
