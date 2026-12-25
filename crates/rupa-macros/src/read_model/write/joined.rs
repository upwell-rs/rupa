//! The rows of the `#[inner_join]` and `#[left_join]` fields with `insert` or
//! `update`: what a model adds to the write graph around its own row, and the
//! bounds that needs.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, Type, WherePredicate};

use crate::column::bound_at;
use crate::model::{mentions_param, option_inner};
use crate::query::JoinOn;
use crate::read_model::parse::{FieldKind, FieldWrites, ReadModel};

use super::children::local;
use super::flat::WriteKind;

/// A joined field whose row is written.
pub(super) struct WrittenJoin<'m> {
    pub(super) ident: &'m Ident,
    /// The joined model: the field's type, or what its `Option` holds.
    pub(super) part: &'m Type,
    pub(super) optional: bool,
    pub(super) writes: &'m FieldWrites,
    on: &'m JoinOn,
}

impl ReadModel {
    pub(super) fn written_joins(&self) -> impl Iterator<Item = WrittenJoin<'_>> {
        self.fields.iter().filter_map(|field| match &field.kind {
            FieldKind::Join { on, writes, .. } if writes.span().is_some() => Some(WrittenJoin {
                ident: &field.ident,
                part: option_inner(&field.ty).unwrap_or(&field.ty),
                optional: field.optional(),
                writes,
                on,
            }),
            _ => None,
        })
    }

    /// The constant expression of the columns by which the base refers to the
    /// row of `join`. A relation the two lack is reported at `span`.
    pub(super) fn link(&self, join: &WrittenJoin<'_>, span: Span) -> TokenStream {
        let (ms, base) = (&self.ms, &self.base);
        let joined = self.base_of(join.part, span);

        match join.on {
            JoinOn::Via(rel) => quote_spanned! {rel.span()=>
                #ms::joined_link_via::<#joined, #base, _>(#rel())
            },
            JoinOn::Inferred | JoinOn::Expr(_) => {
                quote_spanned!(span=> #ms::joined_link::<#joined, #base, _>())
            }
        }
    }

    /// Whether a write of the model adds rows through its joins, and so has
    /// the columns that refer to them to write.
    pub(super) fn inserts_joined(&self) -> bool {
        self.written_joins()
            .any(|join| join.writes.insert.is_some())
    }

    /// The call of `function` for each joined field with `insert`, which adds
    /// what then refers to the row to `links`.
    fn insert_calls(&self, function: &str) -> Vec<TokenStream> {
        let (ms, base) = (&self.ms, &self.base);

        self.written_joins()
            .filter_map(|join| {
                let span = join.writes.insert?;
                let function = Ident::new(function, span);
                let (joined, link) = (self.base_of(join.part, span), self.link(&join, span));
                let (graph, links) = (local("graph", span), local("links", span));
                let row = join.row();

                Some(quote_spanned! {span=>
                    #ms::#function::<#joined, #base, _>(#graph, &mut #links, #link, #row)?;
                })
            })
            .collect()
    }

    /// What inserts the joined rows before the model's own, and the links
    /// that one is then inserted with.
    pub(super) fn joined_inserts(&self) -> (TokenStream, TokenStream) {
        let ms = &self.ms;
        let inserts = self.insert_calls("insert_joined");

        match inserts.is_empty() {
            true => (TokenStream::new(), quote!(links)),
            false => (
                quote!(let mut links = #ms::Vec::from(links); #(#inserts)*),
                quote!(&links),
            ),
        }
    }

    /// What inserts the new joined rows of the model's stored row, `node`, and
    /// has it refer to them, which `node` then is.
    fn joined_additions(&self) -> Option<TokenStream> {
        let ms = &self.ms;
        let inserts = self.insert_calls("insert_new_joined");

        (!inserts.is_empty()).then(|| {
            quote! {
                let mut links = #ms::Vec::new();
                #(#inserts)*
                let node = graph.refer(node, &links);
            }
        })
    }

    /// The `Part::JOINED_LINKS` of a model that inserts joined rows; nothing
    /// for any other, which keeps the trait's none.
    pub(in crate::read_model) fn joined_links(&self) -> Option<TokenStream> {
        let links: Vec<_> = self
            .written_joins()
            .filter_map(|join| Some(self.link(&join, join.writes.insert?)))
            .collect();

        (!links.is_empty()).then(|| {
            quote! {
                const JOINED_LINKS: &'static [&'static [(&'static str, &'static str)]] =
                    &[#(#links),*];
            }
        })
    }

    /// What writes the joined rows of the model's stored row, `node`: the new
    /// ones first, so that the others are checked against what the row refers
    /// to in the end. `node` is then the row as it is after that.
    pub(super) fn joined_updates(&self) -> TokenStream {
        let ms = &self.ms;
        let updates = self.written_joins().filter_map(|join| {
            let (function, span) = match (join.writes.update, join.writes.insert) {
                (Some(span), _) => ("update_joined", span),
                (None, Some(span)) => ("check_joined", span),
                (None, None) => return None,
            };
            let function = Ident::new(function, span);
            let (joined, link) = (self.base_of(join.part, span), self.link(&join, span));
            let (graph, node) = (local("graph", span), local("node", span));
            let row = match (join.row(), join.writes.insert) {
                (row, Some(_)) => {
                    quote_spanned!(span=> #ms::stored_joined::<#joined, _>(#row)?)
                }
                (row, None) => row,
            };

            Some(quote_spanned! {span=>
                #ms::#function::<#joined, _>(#graph, #node, #link, #row)?;
            })
        });

        self.joined_additions().into_iter().chain(updates).collect()
    }

    /// The rows the joined fields hold, each for a deletion of rows of
    /// `deleted`: none of another table, which only the runtime can tell.
    pub(super) fn joined_beside(&self, deleted: &TokenStream) -> Vec<TokenStream> {
        let ms = &self.ms;

        self.written_joins()
            .filter_map(|join| {
                let span = join.writes.span()?;
                let (joined, link) = (self.base_of(join.part, span), self.link(&join, span));
                let row = join.row();

                Some(quote_spanned! {span=>
                    #ms::joined_beside::<#deleted, #joined, _>(#link, #row)?
                })
            })
            .collect()
    }

    /// What writing the joined rows whose model mentions a type parameter
    /// needs for `kind`.
    pub(super) fn joined_bounds(&self, kind: WriteKind) -> Vec<WherePredicate> {
        let ms = &self.ms;

        self.written_joins()
            .filter(|join| mentions_param(join.part, &self.params))
            .flat_map(|join| {
                let part = join.part;
                let base = quote!(<#part as #ms::Part>::Base);
                let FieldWrites { insert, update, .. } = *join.writes;
                let inserted = insert.into_iter().flat_map(|span| {
                    [
                        bound_at(span, quote!(#part: #ms::NestedInsert<#base>)),
                        bound_at(span, quote!(#base: #ms::CanInsert)),
                    ]
                });
                let bounds: Vec<_> = match kind {
                    WriteKind::Insert => inserted.collect(),
                    WriteKind::Update => {
                        let keyed = |span| bound_at(span, quote!(#part: #ms::KeyedModel<#base>));
                        let updated =
                            |span| bound_at(span, quote!(#part: #ms::NestedUpdate<#base>));

                        join.writes
                            .span()
                            .map(keyed)
                            .into_iter()
                            .chain(update.map(updated))
                            .chain(inserted)
                            .collect()
                    }
                };

                bounds
            })
            .collect()
    }
}

impl WrittenJoin<'_> {
    /// The joined row as an `Option` of a reference.
    fn row(&self) -> TokenStream {
        let ident = self.ident;

        match self.optional {
            true => quote!(self.#ident.as_ref()),
            false => quote!(::core::option::Option::Some(&self.#ident)),
        }
    }
}
