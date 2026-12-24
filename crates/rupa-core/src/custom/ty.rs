//! [`CustomType`]: what a type of one's own is, as constant data.

use std::ptr;

use super::EnumLabel;
use super::bits::SaidBits;
use super::name::{TypeName, str_eq};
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
    bits: SaidBits,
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
    /// A PostgreSQL array of one dimension, `element[]`, whose elements may
    /// be `NULL`. Only PostgreSQL has them.
    Array {
        /// The SQL type the elements are bound and read as.
        element: SqlType,
        /// The type a schema declares the elements with, which can carry a
        /// length or a precision that [`element`](Self::Array::element) has
        /// not.
        column: ColumnType,
    },
    /// A set of an enum's labels: PostgreSQL's `BIT(64)`, MySQL's
    /// `SET(..)` and SQLite's `INTEGER`.
    Set {
        /// The enum whose labels the set holds.
        of: &'static CustomType,
    },
    /// Whatever the type [`CustomType::name`] names stores: an enum or a
    /// composite an earlier migration created, or any other type the database
    /// has. See [`CustomType::by_name`].
    Named,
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
    /// It doesn't say which bit a set keeps for each of them: see
    /// [`with_bits`](Self::with_bits).
    pub const fn enumeration(labels: &'static [&'static str]) -> Self {
        Self::of(None, CustomKind::Enum { labels })
    }

    /// The PostgreSQL composite type `name`, of `fields` in their order.
    pub const fn composite(name: TypeName, fields: &'static [CompositeField]) -> Self {
        Self::of(Some(name), CustomKind::Composite { fields })
    }

    /// A PostgreSQL array of elements of `element`, declared as `column`.
    pub const fn array(element: SqlType, column: ColumnType) -> Self {
        Self::of(None, CustomKind::Array { element, column })
    }

    /// A set of the labels of the enum `of`.
    pub const fn set(of: &'static CustomType) -> Self {
        Self::of(None, CustomKind::Set { of })
    }

    /// The type an earlier migration created as `name`, for a column of it in
    /// a plan that has no Rust type for it. An enum or a composite the plans
    /// before this one tell of is written for each engine, with the labels it
    /// has by then; any other name without a schema is written as it is, so it
    /// can be a type of the database's own, such as `varchar(20)`.
    ///
    /// It stores nothing itself: an application binds and reads values of the
    /// Rust type of the column.
    pub const fn by_name(name: TypeName) -> Self {
        Self::of(Some(name), CustomKind::Named)
    }

    const fn of(name: Option<TypeName>, kind: CustomKind) -> Self {
        Self {
            name,
            kind,
            bits: SaidBits(None),
        }
    }

    /// The same enum, which says the bit an application's set of it keeps for
    /// each label on PostgreSQL and SQLite, in the order of the labels.
    /// `#[derive(EnumValue)]` writes the discriminants of the variants.
    ///
    /// Generating a schema from migrations gives its variants these bits. They
    /// change nothing else: no SQL, no checksum, and the enum is still equal
    /// to one of the same name and labels with other bits. An enum with a
    /// bit outside `0..64` can't be in a set, and says nothing.
    ///
    /// # Panics
    ///
    /// If this is no enum with as many labels as `bits`; in a `const`, that is
    /// a compile error.
    #[must_use = "`with_bits` returns the enum with bits and leaves `self` as it was"]
    pub const fn with_bits(mut self, bits: &'static [i64]) -> Self {
        assert!(
            bits.len() == self.labels().len() && !bits.is_empty(),
            "`bits` needs one bit for each label of an enum"
        );

        self.bits = SaidBits(Some(bits));

        self
    }

    /// The bit a set keeps for each label of an enum, as
    /// [`with_bits`](Self::with_bits) gave them.
    pub const fn bits(&self) -> Option<&'static [i64]> {
        self.bits.0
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
            _ => &[],
        }
    }

    /// A composite's fields, in their order; none for another kind.
    pub const fn fields(&self) -> &'static [CompositeField] {
        match self.kind {
            CustomKind::Composite { fields } => fields,
            _ => &[],
        }
    }

    /// The SQL type of an array's elements; none for another kind.
    pub const fn element(&self) -> Option<SqlType> {
        match self.kind {
            CustomKind::Array { element, .. } => Some(element),
            _ => None,
        }
    }

    /// The enum whose labels a set holds; none for another kind.
    pub const fn set_of(&self) -> Option<&'static CustomType> {
        match self.kind {
            CustomKind::Set { of } => Some(of),
            _ => None,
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

    /// Whether this is an array type, which only PostgreSQL has.
    pub const fn is_array(&self) -> bool {
        matches!(self.kind, CustomKind::Array { .. })
    }

    /// Whether only the name of the type is known.
    pub const fn is_by_name(&self) -> bool {
        matches!(self.kind, CustomKind::Named)
    }

    /// Whether this is a set of an enum's labels.
    pub const fn is_set(&self) -> bool {
        matches!(self.kind, CustomKind::Set { .. })
    }

    /// The value a driver read as `text` from a column of this type, without
    /// copying it. An enum's label is a [`Value::Enum`]. Text that is none of
    /// its labels stays text, and the field it is decoded into refuses it
    /// with [`UnknownLabel`](super::UnknownLabel). A set's labels, as MySQL
    /// gives them, stay text, which the set's field reads. A composite or an
    /// array is never text, so the field refuses that text too.
    pub fn read_text(&'static self, text: &str) -> Value {
        match self.kind {
            CustomKind::Enum { .. } => match EnumLabel::find(self, text) {
                Some(label) => Value::Enum(label),
                None => Value::Text(text.to_owned()),
            },
            _ => Value::Text(text.to_owned()),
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
            (Some(name), Some(other)) => str_eq(name.quoted(), other.quoted()),
            _ => false,
        };

        names
            && match (self.kind, other.kind) {
                (CustomKind::Enum { labels }, CustomKind::Enum { labels: others }) => {
                    same_labels(labels, others)
                }
                (CustomKind::Composite { fields }, CustomKind::Composite { fields: others }) => {
                    same_fields(fields, others)
                }
                (CustomKind::Array { element, .. }, CustomKind::Array { element: other, .. }) => {
                    element.same(other)
                }
                (CustomKind::Set { of }, CustomKind::Set { of: other }) => of.same(other),
                (CustomKind::Named, CustomKind::Named) => true,
                _ => false,
            }
    }
}

/// Whether `labels` and `others` are the same labels in the same order,
/// usable in constants.
pub(crate) const fn same_labels(labels: &[&str], others: &[&str]) -> bool {
    let mut i = 0;

    if labels.len() != others.len() {
        return false;
    }

    while i < labels.len() {
        if !str_eq(labels[i], others[i]) {
            return false;
        }

        i += 1;
    }

    true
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
