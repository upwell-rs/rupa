//! What to generate for a schema: [`SchemaOptions`], [`TableOptions`] and
//! [`ColumnOptions`].
//!
//! Options keep their text as given; generating parses it and fails with
//! [`SchemaError::Option`](super::SchemaError::Option) where it doesn't
//! parse.

use rupa_migrate::Engine;

use super::{Capabilities, CompositeOptions, EnumOptions, Planned};

/// What to generate for a schema, and how.
///
/// ```
/// use rupa_build::{Capabilities, ColumnOptions, Engine, SchemaOptions, TableOptions};
///
/// let options = SchemaOptions::new(Engine::Postgres)
///     .capabilities(Capabilities::GET | Capabilities::INSERT)
///     .derive("serde::Serialize")
///     .attribute("#[serde(rename_all = \"camelCase\")]")
///     .database_type("citext", "String")
///     .skip("spatial_ref_sys")
///     .table("notes", TableOptions::new()
///         .name("Note")
///         .column("prefs", ColumnOptions::new().ty("crate::Prefs"))
///         .column("status", ColumnOptions::new().generated(false)));
/// ```
///
/// Tables are named `table`, or `schema.table` outside the connection's own
/// schema. An option naming a table or column the schema doesn't have fails
/// the build. Types, derives and attributes are written in full, as
/// `serde::Serialize`, since they are resolved where the code is generated.
#[derive(Debug, Clone)]
#[non_exhaustive]
#[must_use]
pub struct SchemaOptions {
    pub(crate) engine: Engine,
    pub(crate) planned: Planned,
    pub(crate) capabilities: Capabilities,
    pub(crate) derives: Vec<String>,
    pub(crate) attributes: Vec<String>,
    pub(crate) database_types: Vec<(String, String)>,
    pub(crate) skip: Vec<String>,
    pub(crate) tables: Vec<(String, TableOptions)>,
    pub(crate) enumerations: Vec<(String, EnumOptions)>,
    pub(crate) composites: Vec<(String, CompositeOptions)>,
}

impl SchemaOptions {
    /// Options for a schema of `engine`, generating every table with
    /// [`Capabilities::ALL`].
    pub const fn new(engine: Engine) -> Self {
        Self {
            engine,
            planned: Planned::Refuse,
            capabilities: Capabilities::ALL,
            derives: Vec::new(),
            attributes: Vec::new(),
            database_types: Vec::new(),
            skip: Vec::new(),
            tables: Vec::new(),
            enumerations: Vec::new(),
            composites: Vec::new(),
        }
    }

    /// The capabilities of every entity without its own
    /// [`TableOptions::capabilities`].
    pub const fn capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;

        self
    }

    /// What to do with a planned Rust migration of the crate, when
    /// generating with [`Migrations::schema`](crate::Migrations::schema).
    pub const fn planned(mut self, planned: Planned) -> Self {
        self.planned = planned;

        self
    }

    /// Derives `path` on every entity, besides `Debug`, `Clone` and
    /// `Entity`. A derive given twice, here or for a table, is written once;
    /// two derives of different paths with the same name, such as
    /// `serde::Serialize` and `other::Serialize`, fail the build.
    pub fn derive(mut self, path: impl Into<String>) -> Self {
        self.derives.push(path.into());

        self
    }

    /// Writes the outer `attribute`, such as `#[serde(rename_all =
    /// "camelCase")]`, on every entity.
    pub fn attribute(mut self, attribute: impl Into<String>) -> Self {
        self.attributes.push(attribute.into());

        self
    }

    /// Gives every column whose database type is `declared` the Rust type
    /// `rust`. `declared` is the type as the database spells it, as the
    /// build error for a type without a Rust type shows it, in any case.
    /// A type given again replaces the earlier one.
    pub fn database_type(mut self, declared: impl Into<String>, rust: impl Into<String>) -> Self {
        let declared = declared.into();

        self.database_types
            .retain(|(given, _)| !given.eq_ignore_ascii_case(&declared));
        self.database_types.push((declared, rust.into()));

        self
    }

    /// Generates nothing for `table`.
    pub fn skip(mut self, table: impl Into<String>) -> Self {
        self.skip.push(table.into());

        self
    }

    /// Sets the options of `table`, replacing any set before.
    pub fn table(mut self, table: impl Into<String>, options: TableOptions) -> Self {
        let table = table.into();

        self.tables.retain(|(name, _)| *name != table);
        self.tables.push((table, options));

        self
    }

    /// Generates the enum `name` for the columns or the type that
    /// `options` name, or uses the application's enum of that path with
    /// [`EnumOptions::existing`]. Options for a name given before are
    /// replaced.
    ///
    /// Without this, each PostgreSQL enum type is an enum named like the
    /// type in PascalCase, and so is each enum the migrations declare, shared
    /// by the columns they give it. Each other MySQL `ENUM` or `SET` column is
    /// one named like its table and column, as `OrdersStatus` for
    /// `orders.status`.
    pub fn enumeration(mut self, name: impl Into<String>, options: EnumOptions) -> Self {
        let name = name.into();

        self.enumerations.retain(|(given, _)| *given != name);
        self.enumerations.push((name, options));

        self
    }

    /// Sets the options of the PostgreSQL composite type `ty`, written
    /// `type` or `schema.type`, replacing any set before.
    pub fn composite(mut self, ty: impl Into<String>, options: CompositeOptions) -> Self {
        let ty = ty.into();

        self.composites.retain(|(given, _)| *given != ty);
        self.composites.push((ty, options));

        self
    }
}

/// What to generate for one table.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
#[must_use]
pub struct TableOptions {
    pub(crate) name: Option<String>,
    pub(crate) capabilities: Option<Capabilities>,
    pub(crate) derives: Vec<String>,
    pub(crate) attributes: Vec<String>,
    pub(crate) columns: Vec<(String, ColumnOptions)>,
}

impl TableOptions {
    /// The table's defaults: its name in PascalCase, and the schema's
    /// options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Names the type `name` instead of the table's name in PascalCase.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());

        self
    }

    /// The entity's capabilities, instead of the schema's.
    pub const fn capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = Some(capabilities);

        self
    }

    /// Derives `path` on this entity too.
    pub fn derive(mut self, path: impl Into<String>) -> Self {
        self.derives.push(path.into());

        self
    }

    /// Writes the outer `attribute` on this entity too.
    pub fn attribute(mut self, attribute: impl Into<String>) -> Self {
        self.attributes.push(attribute.into());

        self
    }

    /// Sets the options of `column`, replacing any set before.
    pub fn column(mut self, column: impl Into<String>, options: ColumnOptions) -> Self {
        let column = column.into();

        self.columns.retain(|(name, _)| *name != column);
        self.columns.push((column, options));

        self
    }
}

/// What to generate for one column.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
#[must_use]
pub struct ColumnOptions {
    pub(crate) name: Option<String>,
    pub(crate) ty: Option<String>,
    pub(crate) generated: Option<bool>,
    pub(crate) attributes: Vec<String>,
    pub(crate) skip: bool,
}

impl ColumnOptions {
    /// The column's defaults: its name in snake case, its database type's
    /// Rust type, generated if the database supplies it.
    pub fn new() -> Self {
        Self::default()
    }

    /// Names the field `name` instead of the column's name in snake case.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());

        self
    }

    /// Gives the field the Rust type `ty`, an `Option` of it if the column
    /// is nullable. On a JSON column the field is marked
    /// `#[column(json)]`.
    pub fn ty(mut self, ty: impl Into<String>) -> Self {
        self.ty = Some(ty.into());

        self
    }

    /// Whether whole-row inserts and updates leave the column to the
    /// database, as they do by default for an identity, a computed column
    /// and a column with a default.
    pub const fn generated(mut self, generated: bool) -> Self {
        self.generated = Some(generated);

        self
    }

    /// Writes the outer `attribute` on the field.
    pub fn attribute(mut self, attribute: impl Into<String>) -> Self {
        self.attributes.push(attribute.into());

        self
    }

    /// Leaves the column out of the entity, such as one of a type rupa has
    /// no Rust type for. The entity's rustdoc names it. If it is `NOT NULL`
    /// without a default, the entity can't insert. A skipped column takes
    /// no other option, and a primary key's can't be skipped.
    pub const fn skip(mut self) -> Self {
        self.skip = true;

        self
    }
}
