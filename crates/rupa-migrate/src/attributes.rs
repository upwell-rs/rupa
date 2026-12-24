//! What a migration says of the code generated from the schema it leaves:
//! [`EntityAttributes`].

use rupa_core::ir::TableRef;
use rupa_core::schema::TypeRef;

/// The documentation and the attributes a migration gives to one table,
/// column or type, for the code `rupa-build` generates of it. They run
/// nothing and are not part of a checksum. `schema_change!` writes them.
///
/// They are given in the middle of the plan's steps, so that they are of the
/// table that has the name then, and follow it when it is renamed.
///
/// ```
/// use rupa_core::ir::TableRef;
/// use rupa_migrate::{AttributeTarget, EntityAttributes};
///
/// const TAGS: &[EntityAttributes] = &[EntityAttributes::new(
///     1,
///     AttributeTarget::Table(TableRef::new("tags")),
/// )
/// .docs("Labels attached to notes.")
/// .attributes(&["#[derive(serde::Serialize)]"])];
///
/// assert_eq!(TAGS[0].after, 1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct EntityAttributes {
    /// How many operations of the plan come before them.
    pub after: usize,
    /// What they are of.
    pub target: AttributeTarget,
    /// The documentation of the generated item, if they give one.
    pub docs: Option<&'static str>,
    /// Each attribute as Rust source, `#[..]` included. The paths in it are
    /// those of the generated code.
    pub attributes: &'static [&'static str],
}

impl EntityAttributes {
    /// What is said of `target` after the first `after` operations of a plan.
    #[must_use]
    pub const fn new(after: usize, target: AttributeTarget) -> Self {
        Self {
            after,
            target,
            docs: None,
            attributes: &[],
        }
    }

    /// Gives the documentation of the generated item.
    #[must_use]
    pub const fn docs(mut self, docs: &'static str) -> Self {
        self.docs = Some(docs);

        self
    }

    /// Gives the attributes, each as Rust source with its `#[..]`.
    #[must_use]
    pub const fn attributes(mut self, attributes: &'static [&'static str]) -> Self {
        self.attributes = attributes;

        self
    }
}

/// What [`EntityAttributes`] are of, under the name it has at that step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttributeTarget {
    /// A table, whose entity they go to.
    Table(TableRef),
    /// A column, whose field they go to.
    Column {
        /// Its table.
        table: TableRef,
        /// Its name.
        column: &'static str,
    },
    /// An enum or composite type, whose Rust type they go to.
    Type(TypeRef),
    /// A label of an enum or a field of a composite type.
    Member {
        /// Its type.
        ty: TypeRef,
        /// The label or field.
        member: &'static str,
    },
}
