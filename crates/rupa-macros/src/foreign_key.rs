//! `#[entity(foreign_key(fields = (a, b), references = Target, relation = name))]`:
//! a foreign key of several columns, referencing a composite key, and the
//! declared relation it makes.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::meta::ParseNestedMeta;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident, Path};

use crate::entity::{Relation, relation_items};
use crate::model;

/// One declared composite foreign key.
pub struct ForeignKeyDecl {
    span: proc_macro2::Span,
    fields: Vec<Ident>,
    target: Path,
    relation: Ident,
}

/// A composite foreign key, expanded: its `KeyReference` expression and the
/// relation's items.
pub struct ForeignKey {
    pub reference: TokenStream,
    pub items: TokenStream,
}

impl ForeignKeyDecl {
    pub fn parse(m: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let span = m.path.span();
        let (mut fields, mut target, mut relation) = (None, None, None);

        m.parse_nested_meta(|inner| {
            if inner.path.is_ident("fields") {
                let value = inner.value()?;
                let content;
                syn::parenthesized!(content in value);
                let parsed = Punctuated::<Ident, syn::Token![,]>::parse_terminated(&content)?;

                fields = Some(parsed.into_iter().collect::<Vec<_>>());
            } else if inner.path.is_ident("references") {
                target = Some(inner.value()?.parse()?);
            } else if inner.path.is_ident("relation") {
                relation = Some(inner.value()?.parse()?);
            } else {
                return Err(inner.error(
                    "unknown `foreign_key` option; expected `fields = (a, b)`, \
                     `references = Entity` or `relation = name`",
                ));
            }

            Ok(())
        })?;

        let missing = |what: &str| {
            syn::Error::new(
                span,
                format!(
                    "`foreign_key(..)` needs `{what}`: \
                     `foreign_key(fields = (a, b), references = Entity, relation = name)`"
                ),
            )
        };
        let fields = fields.ok_or_else(|| missing("fields = (..)"))?;
        let target = target.ok_or_else(|| missing("references = Entity"))?;
        let relation = relation.ok_or_else(|| missing("relation = name"))?;

        if fields.len() < 2 {
            return Err(syn::Error::new(
                span,
                "a foreign key of one field is declared on the field: \
                 `#[column(references = Entity)]`",
            ));
        }

        Ok(Self {
            span,
            fields,
            target,
            relation,
        })
    }

    /// The key's `KeyReference` and its relation, with each field resolved
    /// to its column and checked against the target's id parts.
    pub fn expand(
        &self,
        ms: &TokenStream,
        input: &DeriveInput,
        fields: &[model::Field],
    ) -> syn::Result<ForeignKey> {
        let (target, ident) = (&self.target, &input.ident);
        let mut seen = Vec::new();
        let mut parts = Vec::new();

        for ident in &self.fields {
            if seen.contains(&ident) {
                return Err(syn::Error::new(
                    ident.span(),
                    format!("`{ident}` is in this foreign key twice"),
                ));
            }

            seen.push(ident);
            parts.push(fields.iter().find(|f| f.ident == *ident).ok_or_else(|| {
                syn::Error::new(
                    ident.span(),
                    format!("`foreign_key` names `{ident}`, which is not a field"),
                )
            })?);
        }

        let columns: Vec<_> = parts.iter().map(|f| &f.column).collect();
        let tys = parts.iter().map(|f| &f.ty);
        let through = parts
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join("`, `");
        let span = target.span();
        let reference = quote_spanned! {self.span=>
            #ms::KeyReference {
                columns: &[#(#columns),*],
                references: #ms::Reference {
                    table: <#target as #ms::Relation>::TABLE,
                    columns: <#target as #ms::Relation>::ID_COLUMNS,
                },
            }
        };
        let relation = Relation {
            name: &self.relation,
            through: &through,
            target,
            columns: quote!(&[#(#columns),*]),
            check: quote_spanned! {span=>
                fn check<F: #ms::RefersToKey<<#target as #ms::Referenced>::Id>>() {}
                let _ = check::<(#(#tys,)*)>;
            },
            forward: quote!(#ms::key_relation_on(
                new,
                &[#(#columns),*],
                <#ident as #ms::Relation>::COLUMNS,
                earlier,
                <#target as #ms::Relation>::ID_COLUMNS,
            )),
            reverse: quote!(#ms::key_relation_on(
                earlier,
                &[#(#columns),*],
                <#ident as #ms::Relation>::COLUMNS,
                new,
                <#target as #ms::Relation>::ID_COLUMNS,
            )),
        };

        Ok(ForeignKey {
            reference,
            items: relation_items(ms, input, &relation),
        })
    }
}
