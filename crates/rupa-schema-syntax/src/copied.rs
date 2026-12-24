//! The attributes of a migration that are for generated code.

use proc_macro2::Span;
use syn::{Attribute, Expr, ExprLit, Lit, LitStr, Meta, parse_quote};

use crate::attribute::text;
use crate::name::ObjectName;

/// A capability `#[entity(..)]` takes on a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Capability {
    /// `get`.
    Get,
    /// `insert`.
    Insert,
    /// `update`.
    Update,
    /// `update_columns`.
    UpdateColumns,
    /// `delete`.
    Delete,
}

impl Capability {
    /// Every capability, in a fixed order.
    pub const ALL: [Self; 5] = [
        Self::Get,
        Self::Insert,
        Self::Update,
        Self::UpdateColumns,
        Self::Delete,
    ];

    /// The word `#[entity(..)]` names it by.
    pub const fn flag(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::UpdateColumns => "update_columns",
            Self::Delete => "delete",
        }
    }
}

/// Attributes rupa reads, which are never copied to generated code.
const RESERVED: [&str; 5] = ["id", "column", "comment", "entity", "rupa"];

/// What a step says about the generated code of a table, a column or a
/// type: it changes no SQL.
#[non_exhaustive]
pub struct EntityAttributes {
    /// How many of the body's steps come before it: `target` has the name it
    /// has after them.
    pub after: usize,
    /// The word of the step that says it, such as `add`.
    pub span: Span,
    /// What it is about.
    pub target: Target,
    /// The text of the doc comment.
    pub docs: Option<String>,
    /// The attributes, `#[entity(..)]` among them.
    pub attributes: Vec<Attribute>,
}

impl EntityAttributes {
    /// Each attribute as one line of source, the same from a macro and from a
    /// parsed file: `#[serde(rename_all = "camelCase")]`.
    pub fn sources(&self) -> impl Iterator<Item = String> {
        self.attributes
            .iter()
            .map(|attribute| text(parse_quote!(#attribute)))
    }
}

/// What [`EntityAttributes`] are about.
#[non_exhaustive]
pub enum Target {
    /// A table's struct.
    Table(ObjectName),
    /// A column's field.
    #[non_exhaustive]
    Column {
        /// The table.
        table: ObjectName,
        /// The column's name.
        column: LitStr,
    },
    /// A type's enum or struct.
    Type(ObjectName),
    /// A type's variant or field.
    #[non_exhaustive]
    Member {
        /// The type.
        ty: ObjectName,
        /// The variant's label or the field's name.
        member: LitStr,
    },
}

/// Where attributes are written, and which of rupa's have a meaning there.
pub(crate) struct Place {
    /// The place, for an error.
    name: &'static str,
    /// The attributes the caller reads.
    own: &'static [&'static str],
    comment: bool,
    entity: bool,
}

pub(crate) const TABLE: Place = Place {
    name: "a table",
    own: &[],
    comment: true,
    entity: true,
};
pub(crate) const COLUMN: Place = Place {
    name: "a column",
    own: &["id", "column"],
    comment: true,
    entity: false,
};
pub(crate) const ENUM: Place = Place {
    name: "an enum",
    own: &["enum_value"],
    comment: false,
    entity: false,
};
pub(crate) const VARIANT: Place = Place {
    name: "a variant",
    ..ENUM
};
pub(crate) const COMPOSITE: Place = Place {
    name: "a composite type",
    own: &["composite"],
    comment: false,
    entity: false,
};
pub(crate) const FIELD: Place = Place {
    name: "a field of a type",
    ..COMPOSITE
};

/// The attributes of one place, by who reads them.
#[derive(Default)]
pub(crate) struct Split {
    pub(crate) docs: Option<String>,
    pub(crate) comment: Option<LitStr>,
    pub(crate) own: Vec<Attribute>,
    pub(crate) copied: Vec<Attribute>,
}

impl Split {
    pub(crate) fn of(attributes: Vec<Attribute>, place: &Place) -> syn::Result<Self> {
        let mut split = Self {
            docs: docs(&attributes),
            ..Self::default()
        };
        let mut entity = false;

        for attribute in attributes {
            let path = attribute.path();
            let is = |name: &&str| path.is_ident(name);

            if doc_text(&attribute)? {
                continue;
            }

            if place.own.iter().any(is) {
                split.own.push(attribute);
            } else if place.comment && path.is_ident("comment") {
                if split.comment.is_some() {
                    return Err(syn::Error::new_spanned(attribute, "a second comment"));
                }

                split.comment = Some(comment(&attribute)?);
            } else if place.entity && path.is_ident("entity") {
                if entity {
                    return Err(syn::Error::new_spanned(
                        attribute,
                        "a second `#[entity(..)]`; name every capability in one",
                    ));
                }

                capabilities(&attribute)?;
                entity = true;
                split.copied.push(attribute);
            } else if RESERVED.iter().any(is) {
                return Err(syn::Error::new_spanned(
                    &attribute,
                    format!("this attribute has no meaning on {}", place.name),
                ));
            } else {
                split.copied.push(attribute);
            }
        }

        Ok(split)
    }
}

/// The capabilities an `#[entity(..)]` attribute names.
pub fn capabilities(attribute: &Attribute) -> syn::Result<Vec<Capability>> {
    let mut named = Vec::new();

    attribute.parse_nested_meta(|meta| {
        let known = Capability::ALL
            .into_iter()
            .find(|capability| meta.path.is_ident(capability.flag()))
            .ok_or_else(|| {
                let flags = Capability::ALL.map(Capability::flag).join("`, `");

                meta.error(format!("expected a capability: `{flags}`"))
            })?;

        named.push(known);

        Ok(())
    })?;

    Ok(named)
}

/// The text of `#[comment = ".."]`.
fn comment(attribute: &Attribute) -> syn::Result<LitStr> {
    literal(attribute)
        .cloned()
        .ok_or_else(|| syn::Error::new_spanned(attribute, "expected `#[comment = \"..\"]`"))
}

/// Whether `attribute` is documentation text, `#[doc = ".."]`, as a doc
/// comment is. Any other value is refused; `#[doc(..)]` is not documentation
/// text.
pub(crate) fn doc_text(attribute: &Attribute) -> syn::Result<bool> {
    match &attribute.meta {
        Meta::NameValue(pair) if pair.path.is_ident("doc") => match literal(attribute) {
            Some(_) => Ok(true),
            None => Err(syn::Error::new_spanned(
                &pair.value,
                "the text of a doc attribute must be a string literal: a path in it would be \
                 resolved where the code is generated",
            )),
        },
        _ => Ok(false),
    }
}

/// The text of the doc comments among `attributes`, without the space each
/// line starts with.
fn docs(attributes: &[Attribute]) -> Option<String> {
    let lines: Vec<String> = attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("doc"))
        .filter_map(literal)
        .map(LitStr::value)
        .collect();
    let lines: Vec<&str> = lines
        .iter()
        .flat_map(|text| text.split('\n'))
        .map(|line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    let docs = lines.join("\n");

    (!docs.trim().is_empty()).then(|| docs.trim_end().to_owned())
}

/// The text of `#[name = ".."]`.
fn literal(attribute: &Attribute) -> Option<&LitStr> {
    let Meta::NameValue(pair) = &attribute.meta else {
        return None;
    };

    let mut value = &pair.value;

    while let Expr::Group(group) = value {
        value = &group.expr;
    }

    match value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Some(text),
        _ => None,
    }
}
