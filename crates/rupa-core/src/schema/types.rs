//! The parts of the steps that create and change types of one's own:
//! [`TypeRef`], [`TypeKind`], [`TypeChange`] and [`ValuePosition`].

use std::fmt;

use super::ColumnType;
use crate::custom::{CustomKind, CustomType, TypeName};

/// A PostgreSQL type, by name, optionally in a schema.
///
/// ```
/// use rupa_core::schema::TypeRef;
///
/// const STATUS: TypeRef = TypeRef::named("order_status").in_schema("sales");
///
/// assert_eq!(STATUS.to_string(), "sales.order_status");
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeRef {
    /// The schema (`None`: wherever the search path finds it).
    pub schema: Option<&'static str>,
    /// The type's name within its schema.
    pub name: &'static str,
}

impl TypeRef {
    /// The type `name`, without a schema.
    pub const fn named(name: &'static str) -> Self {
        Self { schema: None, name }
    }

    /// The same type in `schema`.
    #[must_use = "`in_schema` returns the qualified type and leaves `self` as it was"]
    pub const fn in_schema(mut self, schema: &'static str) -> Self {
        self.schema = Some(schema);

        self
    }
}

impl From<TypeName> for TypeRef {
    fn from(name: TypeName) -> Self {
        Self {
            schema: name.schema(),
            name: name.name(),
        }
    }
}

impl fmt::Display for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(schema) = self.schema {
            write!(f, "{schema}.")?;
        }

        f.write_str(self.name)
    }
}

/// The kind of a type a step creates, changes, renames or drops.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeKind {
    /// An enum: one of a list of labels.
    Enum,
    /// A composite: named fields. Only PostgreSQL has them.
    Composite,
}

impl TypeKind {
    /// The kind of `ty`, if a step can create it: an array or a set is no
    /// type of its own.
    pub const fn of(ty: &CustomType) -> Option<Self> {
        match ty.kind {
            CustomKind::Enum { .. } => Some(Self::Enum),
            CustomKind::Composite { .. } => Some(Self::Composite),
            _ => None,
        }
    }

    /// The kind's name, as in `enum`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enum => "enum",
            Self::Composite => "composite",
        }
    }
}

/// Where [`TypeChange::AddValue`] puts a new label among an enum's others.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValuePosition {
    /// After every other label.
    Last,
    /// Right before this label.
    Before(&'static str),
    /// Right after this label.
    After(&'static str),
}

/// One change of an existing type. The first two change an enum, the others
/// a composite.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum TypeChange {
    /// Adds a label to an enum. PostgreSQL can't remove one again.
    AddValue {
        /// The new label.
        value: &'static str,
        /// Where it goes among the others.
        position: ValuePosition,
    },
    /// Renames a label of an enum.
    RenameValue {
        /// The current label.
        from: &'static str,
        /// The new label.
        to: &'static str,
    },
    /// Adds a field to a composite.
    AddAttribute {
        /// The new field.
        name: &'static str,
        /// Its type.
        ty: ColumnType,
    },
    /// Renames a field of a composite.
    RenameAttribute {
        /// The current name.
        from: &'static str,
        /// The new name.
        to: &'static str,
    },
    /// Drops a field of a composite.
    DropAttribute {
        /// The field.
        name: &'static str,
    },
    /// Changes the type of a field of a composite. PostgreSQL refuses it
    /// while a column uses the type.
    AlterAttribute {
        /// The field.
        name: &'static str,
        /// Its new type.
        ty: ColumnType,
    },
}

impl TypeChange {
    /// The kind of type the change is for.
    pub const fn kind(&self) -> TypeKind {
        match self {
            Self::AddValue { .. } | Self::RenameValue { .. } => TypeKind::Enum,
            Self::AddAttribute { .. }
            | Self::RenameAttribute { .. }
            | Self::DropAttribute { .. }
            | Self::AlterAttribute { .. } => TypeKind::Composite,
        }
    }
}
