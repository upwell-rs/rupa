//! One `schema_change!`: a migration, and how it is found in a file.

use std::fmt;

use syn::parse::{Parse, ParseStream};
use syn::{Attribute, File, Ident, Item, Path, Token, Visibility, braced};

use crate::attribute::crate_path;
use crate::body::{Body, Direction};

/// The macro's name.
const NAME: &str = "schema_change";

/// A migration, as `schema_change!` takes it.
#[non_exhaustive]
pub struct SchemaChange {
    /// `#[rupa(crate = path)]`: where rupa is, if not at `::rupa`.
    pub krate: Option<Path>,
    /// The doc comments on the migration.
    pub docs: Vec<Attribute>,
    /// The visibility of its type.
    pub vis: Visibility,
    /// The name of its type.
    pub ident: Ident,
    /// What applying it does.
    pub up: Body,
    /// What reverting it does; none if it is irreversible.
    pub down: Option<Body>,
}

impl Parse for SchemaChange {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut krate = None;
        let mut docs = Vec::new();

        for attribute in input.call(Attribute::parse_outer)? {
            if attribute.path().is_ident("doc") {
                docs.push(attribute);
            } else if attribute.path().is_ident("rupa") {
                crate_path(&attribute, &mut krate)?;
            } else {
                return Err(syn::Error::new_spanned(
                    attribute,
                    "a migration takes doc comments and `#[rupa(crate = path)]`; attributes for \
                     generated code go on its steps",
                ));
            }
        }

        let vis = input.parse()?;
        let ident = input.parse()?;

        input.parse::<Token![;]>()?;

        let up = body(input, "up", Direction::Up)?;
        let down = match input.is_empty() {
            true => None,
            false => Some(body(input, "down", Direction::Down)?),
        };

        if !input.is_empty() {
            return Err(input.error("a migration ends after its `down`"));
        }

        Ok(Self {
            krate,
            docs,
            vis,
            ident,
            up,
            down,
        })
    }
}

/// Names the migration only: its tokens have no `Debug`.
impl fmt::Debug for SchemaChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemaChange")
            .field("ident", &self.ident)
            .finish_non_exhaustive()
    }
}

/// Reads `name { .. }`.
fn body(input: ParseStream<'_>, name: &str, direction: Direction) -> syn::Result<Body> {
    let steps;
    let at = input.span();
    let found: Option<Ident> = input.parse()?;

    if found.is_none_or(|found| found != name) {
        return Err(syn::Error::new(at, format!("expected `{name} {{ .. }}`")));
    }

    braced!(steps in input);

    Body::parse(&steps, direction)
}

/// The migration a `schema_change!` at the top level of `file` declares, if
/// there is one. A second is an error: one file is one migration.
pub fn find(file: &File) -> syn::Result<Option<SchemaChange>> {
    let mut calls = file.items.iter().filter_map(|item| match item {
        Item::Macro(item) if item.mac.path.segments.last()?.ident == NAME => Some(&item.mac),
        _ => None,
    });
    let Some(first) = calls.next() else {
        return Ok(None);
    };

    if let Some(second) = calls.next() {
        return Err(syn::Error::new_spanned(
            &second.path,
            "a second `schema_change!`: one file is one migration",
        ));
    }

    first.parse_body().map(Some)
}
