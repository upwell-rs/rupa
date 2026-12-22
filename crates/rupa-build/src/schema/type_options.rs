//! What to generate for enum and composite types: [`EnumOptions`] and
//! [`CompositeOptions`].

/// What to generate for an enum, given with
/// [`SchemaOptions::enumeration`](super::SchemaOptions::enumeration).
///
/// ```
/// use rupa_build::{Engine, EnumOptions, SchemaOptions};
///
/// let options = SchemaOptions::new(Engine::MySql)
///     .enumeration("Status", EnumOptions::new()
///         .of("orders.status")
///         .of("invoices.status")
///         .variant("in progress", "Doing"))
///     .enumeration("crate::Priority", EnumOptions::new().existing().of("tasks.priority"));
/// ```
///
/// On PostgreSQL an enum is one type, named `type` or `schema.type`. On
/// MySQL it is the labels of `ENUM` and `SET` columns, named
/// `table.column`, which must all have the same labels, in the same order
/// if one is a `SET`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
#[must_use]
pub struct EnumOptions {
    pub(crate) of: Vec<String>,
    pub(crate) variants: Vec<(String, String)>,
    pub(crate) existing: bool,
    pub(crate) derives: Vec<String>,
    pub(crate) attributes: Vec<String>,
}

impl EnumOptions {
    /// An enum of no column yet, generated with a variant per label.
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the enum the type of `column`, a MySQL `table.column`, or the
    /// PostgreSQL enum type `type`.
    pub fn of(mut self, column: impl Into<String>) -> Self {
        self.of.push(column.into());

        self
    }

    /// Names the variant of `label` `name`, instead of the label in
    /// PascalCase. A name given again replaces the earlier one.
    pub fn variant(mut self, label: impl Into<String>, name: impl Into<String>) -> Self {
        let label = label.into();

        self.variants.retain(|(given, _)| *given != label);
        self.variants.push((label, name.into()));

        self
    }

    /// Uses the application's enum, whose path the enum is named by,
    /// instead of generating one. The generated code checks at compile
    /// time that its labels are the database's.
    pub const fn existing(mut self) -> Self {
        self.existing = true;

        self
    }

    /// Derives `path` on the enum too, besides `EnumValue`, `Debug`,
    /// `Clone`, `Copy`, `PartialEq`, `Eq` and `Hash`. An enum a MySQL `SET`
    /// column uses derives `enumset::EnumSetType` instead of `Clone`, `Copy`,
    /// `PartialEq` and `Eq`, which that derive implements.
    pub fn derive(mut self, path: impl Into<String>) -> Self {
        self.derives.push(path.into());

        self
    }

    /// Writes the outer `attribute` on the enum.
    pub fn attribute(mut self, attribute: impl Into<String>) -> Self {
        self.attributes.push(attribute.into());

        self
    }
}

/// What to generate for a PostgreSQL composite type, given with
/// [`SchemaOptions::composite`](super::SchemaOptions::composite).
///
/// ```
/// use rupa_build::{CompositeOptions, Engine, SchemaOptions};
///
/// let options = SchemaOptions::new(Engine::Postgres).composite(
///     "address",
///     CompositeOptions::new()
///         .name("PostalAddress")
///         .field("zip code", "zip")
///         .derive("serde::Serialize"),
/// );
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
#[must_use]
pub struct CompositeOptions {
    pub(crate) name: Option<String>,
    pub(crate) fields: Vec<(String, String)>,
    pub(crate) derives: Vec<String>,
    pub(crate) attributes: Vec<String>,
}

impl CompositeOptions {
    /// The type's defaults: its name in PascalCase, a field per attribute
    /// in snake case.
    pub fn new() -> Self {
        Self::default()
    }

    /// Names the struct `name` instead of the type's name in PascalCase.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());

        self
    }

    /// Names the field of `attribute` `name`, instead of the attribute's
    /// name in snake case. A name given again replaces the earlier one.
    pub fn field(mut self, attribute: impl Into<String>, name: impl Into<String>) -> Self {
        let attribute = attribute.into();

        self.fields.retain(|(given, _)| *given != attribute);
        self.fields.push((attribute, name.into()));

        self
    }

    /// Derives `path` on the struct too, besides `Composite`, `Debug`,
    /// `Clone` and `PartialEq`.
    pub fn derive(mut self, path: impl Into<String>) -> Self {
        self.derives.push(path.into());

        self
    }

    /// Writes the outer `attribute` on the struct.
    pub fn attribute(mut self, attribute: impl Into<String>) -> Self {
        self.attributes.push(attribute.into());

        self
    }
}
